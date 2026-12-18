# Contract: a complete working guide for agents

> **Lookup reference: start at [Start here](start-here.md).** Building an app needs
> only that page, and a [recipe](recipes/) answers most questions after it. Open this
> guide at a section for what no recipe covers, or grep it; don't read it front to back.

Use this guide to author, change, inspect, and verify a current Exact application.
It covers the language implemented on `main` on 2026-10-02. Use the [human guide](contract-for-humans.md)
for explanations and complete examples, and the [grammar reference](contract-grammar.md)
for exact forms, built-in functions, tags, and event payloads.

The compiler and executable fixtures are authoritative. Read the repository's
`AGENTS.md`, `rules/RULES.md`, and `rules/DEFERRED.md` before making changes here.
This guide is documentation, not an additional policy layer. Design documents
from Exact's predecessor describe that predecessor and do not establish current
capabilities.

## Contents

- [Orient and choose the right layer](#orient-and-choose-the-right-layer)
- [The implementation loop](#the-implementation-loop)
- [Language inventory](#language-inventory)
- [Values, expressions, and functions](#values-expressions-and-functions)
- [State and action semantics](#state-and-action-semantics)
- [Composition and lifetime](#composition-and-lifetime)
  - [Compound parts and copied components](#compound-parts-and-copied-components)
- [Data requests and side effects](#data-requests-and-side-effects)
  - [A TypeScript package for the data module](#a-typescript-package-for-the-data-module)
- [Sign-in providers (`@exact/oauth`)](#sign-in-providers-exactoauth)
  - [Native sign-in](#native-sign-in-exactsign-in)
- [Supabase](#supabase)
  - [Tools: what a call answers](#tools-what-a-call-answers)
- [Views, layout, and interaction](#views-layout-and-interaction)
  - [Tabular numbers](#tabular-numbers)
- [Menus, dialogs, and popovers](#menus-dialogs-and-popovers)
- [Route scrolling, header bars, and images](#route-scrolling-header-bars-and-images)
- [Composite widgets](#composite-widgets)
  - [Announcing a change](#announcing-a-change)
- [Sound, MIDI and media](#sound-midi-and-media)
- [Native views: touch input](#native-views-touch-input)
- [Native SDK dependencies](#native-sdk-dependencies)
- [Routes and web documents](#routes-and-web-documents)
- [Tabs and stacks](#tabs-and-stacks)
- [Head tags on the web](#head-tags-on-the-web)
- [Time, motion, graphics, and platform facts](#time-motion-graphics-and-platform-facts)
- [Motion that follows a scroll](#motion-that-follows-a-scroll)
- [Geometry reads and native extensions](#geometry-reads-and-native-extensions)
- [Viewport, page lifecycle, and surfaces](#viewport-page-lifecycle-and-surfaces)
- [Inspection and testing](#inspection-and-testing)
- [The driver's operations](#the-drivers-operations)
- [Repair common mistakes](#repair-common-mistakes)
- [Completion criteria](#completion-criteria)
- [CSS layout and painting](#css-layout-and-painting)
- [Text layout and typography](#text-layout-and-typography)
- [Colours and type](#colours-and-type)
- [Importing a shadcn or Tailwind theme](#importing-a-shadcn-or-tailwind-theme)

## Orient and choose the right layer

1. Identify the app, its root `app.contract`, `app.json`, data module, imports,
   authored tests, and requested target hosts. An external app uses `EXACT_APP_DIR`
   with the same Exact build/driver scripts.
2. Read the nearest working example for the feature. Search `contract/corpus/`,
   `contract/cli/tests/it/`, and the app's sources before designing new syntax.
3. Decide whether the change belongs in Contract, the app's data module, its
   optional native/GPU module, or the host. Do not extend the compiler to avoid
   writing an ordinary data-source function.
4. Check the current branch and dirty files. Preserve other work. Do not commit
   unrelated staged paths or use `git stash` in this repository.

| Work | Normal home |
| --- | --- |
| View structure, UI state, event binding | `.contract` |
| Derived labels, record copies, bounded list transforms, a presentation order by one key (`sortBy`) | Contract expressions / `fn` |
| Network, authentication, storage, a stored or locale order, domain algorithms | App TypeScript/Rust data module |
| Device facts | Reserved source with an admitted shape |
| A system control (button, list, switch, picker, menu, tabs, bars) | Contract's native form ([below](#views-layout-and-interaction)); an app native module only where none exists |
| What only the platform's own object can do (a gesture recognizer, a bar's look, drawing into a view) | An access hatch: `hatch="word"` on the node, native code handed its view ([Exact developer reference](reference.md#access-hatches)); `bun exact.mjs hatch <word>` writes the stubs |
| Canvas 2D drawing | Data module's canvas surface |
| GPU scene or game | Optional GPU/game artifact |
| App identity, grants/deploy selection, module placement | App manifest and data-module declarations |

Windows apps default to ink, or CPU when the manifest declares `game`;
`host.windows.painter: "ink"` or `"cpu"` selects either, and `EXACT_PAINTER`
overrides both. Headless drives explicitly use CPU unless
overridden, so inspect the desktop capture too. See the
[Windows painter choices](reference.md#windows-painter) for device selection
and the other platforms' defaults.

For the implementation, the relevant authorities are:

| Question | Source |
| --- | --- |
| Tokens, indentation, escapes | [`lexer.rs`](../contract/syntax/src/lexer.rs) |
| Declarations, statements, elements | [`parser.rs`](../contract/syntax/src/parser.rs) |
| Precedence, templates, callbacks | [`parser/expr.rs`](../contract/syntax/src/parser/expr.rs) |
| Records, locals, callbacks | [`types/records.rs`](../contract/types/src/records.rs), [`types/actions.rs`](../contract/types/src/actions.rs), [`types/lists.rs`](../contract/types/src/lists.rs) |
| Tags, aliases, authored CSS names | [`lower/tags.rs`](../contract/lower/src/tags.rs) |
| Kernel property declarations | [`schema.json`](../kernel/tables/schema.json) |
| Function signatures | [`format.json`](../plan/tables/format.json), field `stdlib`, plus compiler intrinsics |
| Commands and argument checks | [`types/checks.rs`](../contract/types/src/checks.rs) |
| Event payloads and arities | [`analyze/lib.rs`](../contract/analyze/src/lib.rs) |
| Imports and file boundaries | [`cli/sources.rs`](../contract/cli/src/sources.rs) |
| CLI flags and output | [`cli/main.rs`](../contract/cli/src/main.rs), [`cli/build.rs`](../contract/cli/src/build.rs), [`cli/lib.rs`](../contract/cli/src/lib.rs) (diagnostic JSON) |

The design is recorded in LLP 1006, LLP 1017.000 and LLP 1035.005.000.
A proposal in a design document is not an implemented grammar production.

## The implementation loop

In an app made by `exact new`, run its own `exact.mjs` from the app's directory.
`bun exact.mjs update` regenerates that file, so the app's own verbs go in
`app.json`'s `commands` (`"seed": ["bun", "seed.mjs"]` is `bun exact.mjs seed
web`, run in the app's directory), which it reads and update leaves alone.
A command that prepares files a build reads but the app's repository does not
hold, such as a script that fetches photos into a folder Git ignores, goes in
`app.json`'s `before_build` (`["bun", "scripts/fetch.mjs"]`, where `bun` is
the Bun that runs `exact.mjs`, so it runs on every host): each verb that
builds, runs, compiles or checks the app runs it first in the app's
directory, and stops if it fails. Make it finish at once when the files are there.
`exact.mjs`'s `contract` verb is Exact's compiler, with paths relative to where you run it:

```sh
bun exact.mjs contract types app.contract -o app.contract.d.ts   # what app.ts imports
bun exact.mjs contract build app.contract --json
bun exact.mjs contract symbols app.contract
bun exact.mjs contract fmt --stdout app.contract
bun exact.mjs contract vocab padding                              # is it accepted, and how
bun exact.mjs web
```

Inside the Exact checkout, for its own apps, the same commands are
`cargo run -q -p contract -- <command> apps/<name>/app.contract …` and
`bun host/web/dev.mjs --app <name>`. Run `bun install --frozen-lockfile` there once.

To preview a component declared in your app's root, add a frame such as
`frames/card.contract` inside the app. Its first component is the preview's
root. It can pass props to the app's components and use the app's data handlers.

```text
use Inspector from "../app.contract"
component Frame
  view
    Inspector(title="Card")
```

Run `bun exact.mjs web` from the app directory and open
`/__dev/frames/card/` on the dev server. Each `frames/<name>.contract` has
its own URL. Editing a frame refreshes the pages whose compiled content
changes. An error appears in the affected frame, which keeps its last good
view while you edit. The server builds up to half the available CPU count in
parallel (at least one frame), with open pages first. The app builds
independently. On a shared 12-core M4 Pro, opening 20 frames with six builders
took 6–13 s and peaked at 1.5–1.7 GiB. An unbounded run took 8.9 s and
peaked at 3.3 GiB. The limit can delay the last frame on a busy machine. A change
to an input with unknown readers rebuilds every active frame. Frame URLs
serve the app’s public `assets/` and `deck/` files on request. A changed
public asset refreshes the frames that name or requested it. A file whose
bytes enter the compiled output rebuilds its readers.

To supply sample data, place a TypeScript module named `card.fixture.mts`
beside `card.contract`. Export an object keyed by the app's TypeScript
source names. Each handler receives the same arguments as its handler in
`app.ts`. This frame gives `frameData(title)` a fixed size.

```ts
import type { TypeScriptSources } from '../app.contract.d.ts';

export default {
  frameData: ([title]) => ({ title, width: 320, height: 200 }),
} satisfies Partial<TypeScriptSources>;
```

The frame calls the fixture for `frameData` and the app for every other
source. A fixture can return an empty list or throw to exercise an error
state. Editing or removing the fixture updates its frame. The app's release
build and other frames use their own handlers.

From the Exact checkout, build the frame with
`bun host/web-js/build.mjs /path/to/app --frame frames/card.contract --out /path/to/app/target/card`
and serve the output directory. The app supplies the design, theme and declared
data sources. A frame that needs navigation declares its own routes.

Use `build --json` before and after the edit. It returns one JSON array with the
compiler's errors and every unaccepted warning. Diagnostics with the same id,
file, line, column and message appear once, and limits count distinct entries.
An empty array means there were no diagnostics. Text builds show the first 20
ranked warnings and report how many were left out. With `--json`, stderr stays
empty apart from a note if the compiler itself needs to build. The app launcher
appends `app.ts`'s type errors (`typescript-TS2322`, …) to the same array. Keep the
exit status: 0 success, 1 compilation/I/O failure, 2 invalid invocation. Read all
diagnostics, including related locations, before making the next repair. Each has
a `severity`: `"error"` refuses the build; `"warning"` (after the errors, also on a
success) builds and runs but is not what you meant, such as a header node the iOS
bar hides (`lower-header-unplaced`: beside the heading in its own box, except a
symbol image the title draws beside its text), a route's `header` a box below the route,
which iOS leaves in the page (`lower-header-nested`), a heading header at the head of
an app with no navigation route (`lower-header-routeless`: a lone `navigationKey`
is only a root; add a navigation root holding
a separately keyed screen whose first child is the header, or give the header
`appearance="none"` to keep it drawn as written on iOS), a content heading that says the bar's title
again (`lower-title-twice`), a tab bar of one tab (`lower-single-tab`), a
`button` with no words and no `aria-label` (`lower-button-unlabelled`), a dialog's
role on a box (`lower-dialog-role`), a literal composite role with no built-in keys and no `key`
handler (`lower-role-keys`), an `aria-level` with no `role="heading"`
(`lower-level-without-heading`), a content-box `width="100%"` with padding, wider than
its parent by the padding (`lower-width-padding`), a positive written border width without
a written line style (`lower-border-unstyled`), a box whose fixed width ceiling cannot grow
with its text at accessibility sizes (`lower-text-px-width`; use `rem` for the width and its bounds), a bare
`line-height=28`, which is 28 times the font size, not 28 points (`lower-line-height-multiplier`),
screens swapped by an `if` over a state, at the top of the view or inside a route (`lower-screen-by-state`), a count before a plural noun, `${n} cards`
(`lower-count-plural`), a row of the app's records that searches another table of them,
`users.filter(u => u.id == p.userId)` in `for p in posts` (`lower-row-lookup`), a
row that walks its own list, `tokens.slice(0, i)` in `for t, i in tokens`
(`lower-row-own-list`), a
symbol by an alias, not its role (`lower-symbol-alias`), a
`performanceNow()` time sent to a source (`type-performance-now-persisted`), the
launch's `time.epochAtZero` or `time.seed` as a resource's identifying argument, or a
value equal to one at launch (`time.epochAtZero + tick * 60000` while `tick` starts at
0), which keeps its kept answer from ever showing at launch: pass it after `with`
(`lower-resource-launch-identity`), a
state read after its own action assigned it (`analyze-read-after-assign`), a
literal colour that stays the same in dark mode (`lower-colour-one-scheme`: a build's
text says several in one line, its first three sites; `--json` names each), a `list` holding a `section` with no `appearance`, which is neither
a grouped list nor a list of cells (`lower-list-section`), and a
name or key a host would refuse or ignore at run time: a
swipe row's `swipeTrailing` naming a button outside its `scroll` (`lower-swipe-wiring`),
a navigation root's `navigationKey` that never meets its routes' (`lower-navigation-key`),
a literal `navigationSplit` no host reads, such as `"none"` on a box that is no route (`lower-navigation-split`; under
the same id the build fails for a computed one on such a box, which could be a placeholder the compiler cannot place,
and for a `"placeholder"` that is no plain box, outside every route, not its route's own child, repeated by a `for`
inside the route, a popover or with a `portal` other than the literal `portal=""`; which route is a stack's first or a three-column middle, whose placeholder shows, is known
at run time), an `image` source
that is a bare word, neither a symbol nor a file (`lower-image-source`), an `image`, `video` or `audio`
file outside `assets/`, which the app would ship without (`lower-asset-path`), and a literal `RoundButton`
label of more than the 7 characters its circle holds (`lower-round-button-label`); each names its repair, and fixing it is part of the edit.

Formatting is explicit. `fmt --stdout` previews, `fmt --check` checks, and plain
`fmt` writes. Formatting changes spacing and breaks only: a result that would
parse to a different program is refused (`fmt-tree-change`) and nothing is
written. Avoid formatting unrelated files. `symbols` reports definitions
and references, with component interfaces and inferred action effects. Search
by exact name with `symbols file.contract --name name`.

After compiling, build and drive the actual app. From an `exact new` app:

```sh
bun exact.mjs test web                          # the app's *.test.contract and tests/*.test.contract; builds a stale web app first
bun exact.mjs agent web tree "tap add" state logs "screenshot out.png"
bun exact.mjs agent web --size 390x844 "screenshot phone.png"   # a phone-sized viewport
```

`test --only <pattern>` runs only the tests whose name contains that text.
`verify` runs named test files as a partial, unrecorded run. In headless
Chrome, `test web` runs tests in parallel, `--jobs <n>` at a time (default
the CPU count, at most 4; or `--workers <n>`, `EXACT_TEST_JOBS` or
`EXACT_TEST_WORKERS`), and reports them in file order. A local backend the app
calls (an app server, or a Snapback dev server, which `fresh` needs), a page at
an http(s) `--url`, or a fixed port (`--port` or `EXACT_PORT`) runs every test
one at a time. `test web` and `agent web` reuse the last web build when no
input changed; `--no-cache` (or `EXACT_NO_CACHE=1`) rebuilds.

`bun exact.mjs verify` also checks the app's own Rust crates, such as `data/` and
`gpu/` (its host crates, such as `ios/` and `web/`, are skipped, and an app with none
skips this). It runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`
and `cargo test --no-fail-fast`, offline and with the locked dependencies, fetching the
locked sources once if some are missing. A failed unit test
always fails `verify`. Formatting and clippy findings are reported, and they fail
`verify` only under `--strict`. `verify --json` adds a `rust` section.
Cargo's warning that a crates.io patch exact2 requires (by its name and its path under
exact2's `vendor/`) went unused is left out of these checks and of the web build's
warnings; an unused patch of the app's own, or one at another path, is still reported.
`bun exact.mjs test rust [-- <cargo test args>]` runs the same three checks alone.
It needs no UI host build and no `node_modules`, and it fails on any formatting,
clippy or test failure. It exits 2 when the app has no Rust crates of its own.

`verify ios --touch platform` sends every test tap through XCTest; drags, swipes and taps
on the app's own native views (its iOS modules and hatches) already go through it. Other hosts refuse the flag.

On macOS and the iOS simulator, `agent` and `test` check the native build once
at startup and use it for every launch, including an authored test's `reload`
(LLP 1012.001.000 D1). Edits made during the run are checked by the next run.

The web carrier opens at 420×900; `--size <w>x<h>` (before the operations) opens
another viewport, and a test's first step `size <w>x<h>` does the same for that test.
`resize <w>x<h>`, an operation and a test step, resizes it mid-drive as a person
dragging the window's edge would: the browser's viewport, a macOS window, the
Linux presenter (the driver's op also takes `resize <w> <h>`; a test step takes only
`<w>x<h>`). iOS refuses a mid-drive `resize`; a size given at launch (`--size`, a
test's `size` line) is laid out at that viewport, scaled to fit inside the device's safe
area, so no safe-area inset, layout region or route's clearance is the device's, only
what UIKit's bars cover. The hinge is read where it crosses the viewport.
`close`, an operation and a test step, presses the window's close button as ⌘W
or the red button would (the agent's window is never key, so a typed ⌘W reaches
nothing): the window asks its `beforeunload` first, and the reply says
`closed: true`, or `closed: false` for a window a handler kept (the web's
"Leave site?" is answered "Stay"). macOS and the web; iOS and Linux refuse it.
`--storage <name>` gives a drive a named scratch store, kept between drives on
macOS, iOS and Linux until one passes `--reset-storage`, and on web Chrome when the
next drive passes `--keep-storage` (a browser profile served on one port per
name; a Firefox or WebKit drive starts fresh each time, so a name there lasts
for the drive, including its `reload`). A native drive that names none uses the
store `default`, kept the same way, as the app keeps its files from launch to
launch. A drive that compares with a reference (`screenshot … compare`) starts
empty on every host unless it passes `--keep-storage`, so a plain drive after
one can show what an earlier plain drive stored. A web drive without one has no
app storage: an `app:/` file read finds an empty store (code `ENOENT`, as a
fresh install's first launch does), and a write or SQLite request is refused (`storage
is unavailable in agent mode unless the drive names a scratch store (--storage
<name>)`), so an app that keeps its data there does nothing on a write; a chosen document (`doc:/`)
still opens under its grant. That store, and an authored test's own store, includes
a data module's `secret.keep`: files in the named scratch tree on Apple and Linux,
and the page's `localStorage` on the web ([web sessions](recipes/web-sessions.md)).
Apple native modules use that store's data, cache and temporary roots too; a fresh
drive clears them, and only picked temporary documents are cleared on each launch.
A nameless drive keeps no secrets.
To show what survives a restart on any host, use an authored test's `reload` step (below).

The driver prints each reply in a short text form. A `tap` or `type` is one line
(`tapped #15 "add" · delivery platform · epoch 2 · clock 0 ms`); a failed one starts
with `ERROR`. `state` prints one line a section (`slots {"count":1}`) and leaves out
the empty ones (null, `[]`, `{}`); one over 8 KB prints its size, its small sections,
the others' sizes, and how to read one (`state resources`, `state feed.0`) or all of it
(`state --full`). `state <name>` reads a state, derive, resource or section of the
record, even where a view carries the same name. Every other reply is one line too
(`clock 600 ms · settled · epoch 5`, `screenshot out.png · 420×900 · …`).
`--json` prints every field of every reply, one JSON object a line.
`--scale <n>` shrinks each screenshot to n pixels a point: an iPhone's are
1206×2622 at its own 3, 402×874 with `--scale 1`, one pixel a point as on the
web, at about a ninth of the pixels. An app's `bun exact.mjs agent ios|macos`
takes `--scale 1` unless told otherwise; ask for more only to check fine pixels.
On a physical iPhone (`agent ios --device`), a still screenshot takes the display
through Xcode (`pixels="display"`), including video, system bars and the visible
software keyboard. Its dimensions are in screen points (`captureSpace="screen"`)
when the app can confirm them. Otherwise the driver keeps the original PNG at
its native pixel size and reports those dimensions with `scale: null`.
A still taken during a held contact also uses the display and skips the motion wait.
The driver checks app focus before and after capture. If focus changes or it
cannot confirm focus, the reply notes that the display may show another app
or a system overlay. Scaling a display still keeps its embedded RGB colour profile.
`check` uses the same display source on a phone. If the capture cannot be
matched to the app's observation, `check` retries once and reports an
incomplete check if the retry fails.
`window app` and timed films take the app's drawing (`pixels="app"`).
On a simulator, `screenshot <png> display` takes the full screen and reports the
same screen geometry and keyboard fields. A display reply names authored header
nodes UIKit's navigation bar omits under `unshown`.
On a simulator a `window` screenshot's pixels are the display's (`pixels="display"`):
glass, blur and the keyboard as the device draws them. So are a plain one's where glass
or a blur lies in the page; where the display cannot be read (the app not in front, an
overlay) the reply says its materials are approximate, and why.
On the web a still `screenshot` holds finite animations at their end, and its reply adds
a `note` that says so. A timed film (`over <ms> every <ms>`) shows motion in flight.

Inside the Exact checkout, for Caltrain:

```sh
bun host/web/build.mjs caltrain-web
bun scripts/agent.mjs web tree "tap change-station" "type station-search Palo" state logs
bun scripts/agent.mjs web --test apps/caltrain/app.test.contract
```

`--test` prints each test's `ok`, `FAIL` or skipped line as the test ends, not when the run ends. While a test runs past 30 s, `--test` prints a
`still running test "<name>": <time>, at line <n> of <last> (<op>)` line to stderr every 30 s. This line is not a result.

For an external app driven from the Exact root, set `EXACT_APP_DIR` on both build
and drive. A stale
artifact is a failed verification; rebuild what the driver names. A successful
Cargo rlib build does not prove a native app launches or behaves correctly.

tvOS uses the iOS presenter and plan: `bun host/apple/build.mjs --tvos
caltrain-apple --run` builds and launches on an Apple TV simulator. TypeScript
apps provision lean Hermes for `tvos-simulator` once per machine. On a container,
`focusGuide="auto"` makes an entering remote move return to its last focused
descendant, or its first focusable descendant. Other hosts ignore it, including
when the value is bound. On the first root, `overscan="scale | inset-bounds | none"`
sets the screen's `overscanCompensation`; unsaid, the screen keeps the one tvOS
gives it, and other hosts ignore it. The Apple TV simulator applies no mode: its
safe area stays 60 points at the top and bottom and 80 at the sides, so check a mode
on an Apple TV. The agent driver has no tvOS target yet.

A script drives the same session in JavaScript: `const s = await open({ host:
'web', app, epoch, timeZone, storage, size: [390, 844] })` from `scripts/agent.mjs`
(`size` is `[width, height]`, or the CLI's `'390x844'`), then
`s.tap(target, opts)`, `s.type(target, text | { key })`, `s.clock(arg)`,
`s.tree()`, `s.state()`, `s.logs()`, `s.layout()`, `s.screenshot(path)`,
`s.resize(width, height)`, `s.prefer({ … })`, `s.perf(target)` and `s.close()` — the
CLI's operations by the same names. Their replies are the CLI's `--json` output: `s.tree()`
is `{ roots, nodes: [{ id, type, depth, props: { testId, text, value, … }, children }] }`,
every node in one preorder list (`depth` and `children` give the nesting),
with `generation`, `epoch`, `incarnation` and `clock` on replies. `generation` advances
once per committed replacement or carried reboot; `epoch` continues across it, while
a new kernel can repeat `incarnation`. `state.replacement` names root slots dropped
because they are gone (`no place`) or their type changed (`type changed`).
`s.state()` is `{ slots, derives, resources,
pending, … }`. `app` is the app's name; an app outside the Exact
checkout is found through `EXACT_APP_DIR` (its directory), as its own `exact.mjs agent`
sets it, so a script run with plain `bun` sets it to the app's directory too
(`EXACT_APP_DIR=/path/to/app bun verify.mjs`; a script that `app.ts` never imports
is no build input); the working directory alone does
not select the app, and `webDist` alone does not select an app. `s.op(request)` is the
host's wire beneath them: it addresses views by numeric `id`, and it refuses a
request it would answer by doing nothing (a `target`, an unknown op, a web
`tap` with no browser input behind it). A reload or a raw browser step goes
through `s.carrier` (`reset({keep: true})` reloads the current browser history
entry with its store and agent launch facts, keeping Back and Forward entries;
`evaluate`, and on Chrome `call`, drive raw browser steps;
`evaluate` takes an expression string or a function of no arguments, which runs in the page,
so it sees none of the script's variables).

Use the existing six repository checks for repository changes. Do not add a
new global check or fixture framework for an ordinary app edit. For documentation,
compile complete examples, parse authored tests, and check local links.

## Language inventory

| Form | Placement | Meaning |
| --- | --- | --- |
| `use A, B as C from "./file.contract"` | File | Names from another file; nothing unnamed comes along (LLP 1091); `contract fmt --uses app.contract` writes the lines `contract-use-missing` names |
| `use Card from "@acme/ui"` / `use Activity from "exact:motion"` | File | A package's names (from `node_modules`), or a built-in's: `exact:motion`, `exact:content` ([content components](#content-components-exactcontent)) |
| `shape Name` | File | Finite record with typed fields |
| `fn name(arg: T): U = expr` | File | Effect-free, nonrecursive expression function |
| `style Name` | File | Literal style attributes |
| `keyframes Name` | File | Constant animation frames |
| `font "Family" = "path.ttf"` | File | Bundled family from a TTF, OTF or WOFF2 file; block form supports faces |
| `routes nav` | Root file | Route table and implicit router state |
| `component Name` | File | Root (first component) or reusable child |
| `test "description"` | Test file, normally | Agent interaction steps; not a plan assertion block |
| `props` / `inject` | Component | Typed interface / inherited bindings |
| `provide` | Component | Whole-view provider bindings, one per line |
| `slot` | Component | Accept caller-authored children |
| `state name = expr` / `state name: T = expr` | Component | Stored state; its type is inferred unless declared |
| `derive name = expr` | Component | Dependency-driven computed value |
| `resource name = source(args) as shape T` | Root or bounded child | Reactive data request |
| `mutation name as shape T [queue \| parallel]` | Root or bounded child | Optional reply slot for explicit sends |
| `action name(args)` | Component | Event transaction; effects inferred |
| `task name mount` / `task name when cond [key=expr]` | Root or bounded child | One timer/frame schedule or keyed change action, always or while `cond` holds |
| `view` | Component | UI tree |

Top-level declarations begin in column 1. Indent with spaces. Comments use `//`.
Use double quotes for strings and backticks for templates. Names admit CSS
hyphens, so write `a - b` for subtraction between identifiers. Units are quoted
(`"12px"`, `"50%"`), not number suffixes. Element attribute continuation lines
are deeper than the element and begin with `name=`. Parentheses permit multiline
calls and expressions without creating an indentation block.

Only sixteen words are refused as names, and only where a name is bound (a
state, prop, parameter, `let`, `for` item, shape name, …): `when`, `if`, `else`,
`for`, `in`, `match`, `case`, `as`, `fn`, `and`, `or`, `not`, `true`, `false`,
`none`, `some`. Every other keyword (`key`, `state`, `from`, `refresh`, `view`, …)
is an ordinary name there, so `action searchKey(key: string)` and `action refresh`
compile. Shape fields, named arguments and members take any word
([grammar](contract-grammar.md#lexical-rules)).

A `shape` also cannot take the name of a shape the compiler declares. Every app has
`Geometry`, `Failure`, `Picked`, `Selection`, `DOMRect`, the event payloads such as
`MouseEvent` and others; the refusal (`type-duplicate-shape`) names the clash. An app
that declares `routes` also has `Router`, `Tab`, `Entry`, `Params` and `SharedFiles`
(`type-shape-reserved`), so a shape named `Entry` compiles until the app gets routes.
Give the app's shape a longer name, such as `LogEntry`.

`contract vocab` prints the card, what an app writes in one read (at most 12 KB: every
function, the tags with their attributes and events, each part's call, the test steps,
the agent's operations, and how to do a second screen, a sheet, a timer, colour, data, a
test; `docs/card.md` is the same text, checked in); `contract vocab --all` lists every built-in tag, attribute, CSS
property and standard function the compiler accepts, with each property's value kind and
default and each function's signature; `contract vocab <name>` answers for one (a function's rules and
an example too: `contract vocab formatDate`), or says what to write instead
(`contract vocab sort`). For an enum property `contract vocab` lists the keywords the
compiler admits and names those it refuses (`; refused: …` in text, `refused` in `--json`);
`--json` carries each row's keywords as `values`, `buttonStyle`'s too. Check there before
guessing at CSS or a function.

## Values, expressions, and functions

An expression Contract accepts means what the same TypeScript means, except as
this table says (LLP 1116.016 D1; `semantics/corpus/typescript/` checks each
against JavaScript), and a TypeScript form Contract refuses is refused with
what to write. Nothing runs because a value changed (no `useEffect` or watch).

| Contract | Because |
| --- | --- |
| No truthiness: a condition is a `bool` (`if name != ""`) | every condition says what it tests |
| Absence is an option (`none`, `some(x)`, `match`), not `undefined` or `null`; no `??` or `?.` | a value whose type has no absence is never absent |
| A value never changes: no `push`, `sort`, `xs[i] = …`; `concat`, a record copy | an action is one transaction |
| `==` compares lists and records by value; no `===` | values have no identity |
| A string is well-formed: a lone surrogate becomes U+FFFD (`"😀".slice(0, 1)`) | every host holds Unicode scalar values |
| A stored number is finite: a commit that would put `NaN` or `Infinity` in a state or derive is refused, and the write that caused it does not land | every host can carry it |
| A resource or `send` argument must contain only finite numbers, including inside lists, records and options; the runner refuses the call before asking its source and names the argument position | Rust and TypeScript sources accept the same values on every host, whether placed on the main thread or a worker |
| `toFixed` and the format functions print `""` for a non-finite number | one rule for every format |
| Names hold hyphens, so subtraction takes spaces (`a - b`) | CSS's names |
| A binding's list work is bounded (65,536 steps); a row's own binding has its own bound, so a row that searches another table costs rows × items (`lower-row-lookup`), and one that walks its own `for`'s list grows with it until the binding is unset (`lower-row-own-list`) | determinism on every host |
| No comparator sort: `sortBy(xs, x => key)` orders by one number or string key, stably (`"desc"` third; a second key is an earlier `sortBy`). Grouping, joining, aggregates and a stored or locale order are the data module's; the view names an order it relies on where it reads it (`loadTasksByDueDate()`) | a view computes what it shows, the same on every host |

- Types are `number`, `string`, `bool`, declared shapes, `option<T>`, `T[]`,
  and `action` for behavior interfaces. Do not emit authored `any` or object types.
- `[a, b, c]` is a list of its items, which may span lines and keep a trailing
  comma; the items have one type, met as a ternary's arms are (`[none,
  some(1)]` is an `option<number>[]`; `[1, "a"]` is `type-list-item`).
  `xs.concat(ys)`, `xs.slice(start, end?)`, `xs.includes(x)` and
  `xs.indexOf(x)` are the web's array methods: `[...xs, x]` is
  `xs.concat([x])`, `includes` finds a string, number or bool (by
  SameValueZero, as the web does) and `indexOf` says where (by `===`: `NaN` is
  never found, `-1` for none). Over text, `s.indexOf(t)` is a position in
  UTF-16 code units, and `s.split(", ")` cuts text into a `string[]`
  (recipient chips). A list the
  screen keeps for the session — a selection, open or collapsed ids, per-row
  offsets — is `state` built this way; a list the app keeps across launches, or
  a server owns, belongs to the data module, and so do grouping, aggregates
  and a stored order (a view orders what it holds with `sortBy`):

  ```contract
  state collapsed = []
  action toggle(id: string)
    collapsed = collapsed.includes(id) ? collapsed.filter(c => c != id) : collapsed.concat([id])
  ```
- `none` and `[]` need an inferable element type. A state initialized by either
  usually gets that information from later assignments; a typed argument or
  the other conditional/match arm can also supply it, and a state may declare
  it: `state picked: option<Item> = none`, `state ids: string[] = []`.
- An option directly inside an option is refused (`type-option-option`):
  `option<option<T>>` written, `some(none)`, `first` or `at` of a
  `option<T>[]`, a mutation `as shape option<T>`. The web erases `some`,
  so `some(none)` would be `none` there; hold the inner option in a record
  field. A type nests at most 64 deep, through shapes, lists and options
  (`type-too-deep`).
- One evaluation (an action body, a derive, a binding, a key, an argument)
  takes at most 65,536 list steps (each `map`/`filter` body run, each item
  `join` prints or `concat`/`slice`/`split` keep, each item `includes` or
  `indexOf` scans), builds strings of at most 64 MiB of UTF-8, and values of at
  most 2²⁴ values and 64 MiB of string bytes. Every target refuses the same
  step with the same reason: an action is refused with nothing changed; a prop
  or style binding's row is unset, with one journal line naming its site and
  the trap until it evaluates to a value again, and the app goes on; an `if`,
  `match` or `for` subject, a key, a row's state initializer, a surface
  argument or a virtualized list's own options stops the runner (LLP 1090,
  LLP 1017.003 D3). Every build keeps `Trap(Kind { pc: N })` verbatim, then
  names the evaluation and bound in words: a derive or action's name, a resource
  argument, a state initializer, or the view and plan site with its event
  argument, subject, key, initializer, surface argument or list option. The JS
  target names the site alone. Arguments count from 1. A binding already names
  its site and row, so it adds only the bound. An inlined child derive or `fn`
  names its reader; the pc is local to that code body, not a source location.
  On the JS target, a trap refusal or trap poisoning also names the first four
  distinct actions entered in the commit. The journal line appears in a
  development build's browser console, as do the first poisoning and the onset
  of a binding trap. Release builds record these lines in the journal.
- A state's initializer runs before any resource answers and before any derive:
  it reads props, injects and the states declared above it, nothing else
  (`type-initializer-scope`). Derive a value from a resource instead, or keep
  per-row state in a component used inside `for`.
- `Shape(field=value, …)` constructs every field exactly once.
  `Shape(base, field=value, …)` copies a base of the same shape and replaces fields.
  The one positional base comes first. Compiler-owned shapes are not constructible.
- Use field access, arithmetic, comparisons, boolean operators, ternaries, and
  exhaustive option matches. There is no truthiness or optional chaining.
- Inline match is `match x { case some(v) => a, case none => b }`; the comma is
  required and the `some` arm comes first. The block statement/view form has
  separate indented `case` arms.
- `xs.map((x, i) => expr)` and `xs.filter(x => bool)` return values, not nodes.
  `xs.join(separator)` accepts primitive items. `first(xs)` and `xs.at(i)`
  return options; `at` supports negative indices.
- Two strings compare with `<`, `<=`, `>`, `>=` in UTF-16 code-unit order, as on
  the web (`end > start` for `"HH:MM"` times). `s.slice(0, -1)`,
  `s.replaceAll(find, with)` and `s.toLowerCase()` are the web's string methods.
- Numbers have `floor`, `ceil`, `round` (JavaScript's `Math.round`: `round(-2.5)` is
  -2), `min`, `max`, `%`, `formatNumber` (`"compact"` is `1.2K`, `"decimal"` `1,234.5`,
  `"percent"` `26%`, `"currency", "USD"` `$1,481.47`), `toFixed` and `formatDecimal`. A
  field's text is a number through `match parseNumber(s) { case some(n) => …, case
  none => … }`: a decimal numeral, trimmed, or `none` (`"12px"`, `""`).
- Money is a count of cents printed with `formatDecimal(cents, 2)`, which is
  exact (`1234` is `"12.34"`, `-5` is `"-0.05"`). A price held as dollars
  becomes cents with `round(price * 100)`, which is right for a price of at
  most two decimals under a trillion (`19.99` is `1999`, though `19.99 * 100`
  is `1998.9999999999998`); past about `3.5e13` the double cannot hold the
  cents, and a half cent such as `1.005` has no exact binary value and
  becomes `100`, so keep money in cents from the source when amounts can
  have more places (tax, a split bill). `formatDecimal` of a number that is
  not an integer prints `""`, so round first. `x.toFixed(2)` is the web's
  `x.toFixed(2)`, for a measured number (`km.toFixed(1)`): it rounds the
  binary value too (`(1.005).toFixed(2)` is `"1.00"`) and sums of dollars drift
  (`0.1 + 0.2`), which is why money is counted in cents. `formatDecimal` takes `digits` as
  a whole-number literal (0–20); `toFixed` takes a literal or computed whole number (0–100;
  an out-of-range computed count prints `""`, `-0` is `0`), and both print `""` for `NaN` or
  `Infinity` (JavaScript's `toFixed` prints `"NaN"`).

```contract
component Cart
  state cents = 1999
  state km = 12.34
  view
    column
      text `Total $${formatDecimal(cents, 2)}` testId="total"
      text `${km.toFixed(1)} km` testId="distance"
```
- Dates: `formatDate(ms, offset, "iso")` is `YYYY-MM-DD`, and `calendarDiff(from, to,
  "years")` (or `"months"`) is the whole periods between two such dates as an
  `option<number>`, counted as an age is (a Feb 29 birthday has its year on Mar 1).
  `formatDate(due, 0, "medium")` labels a picked `YYYY-MM-DD` day directly;
  a key keeps its calendar day at every valid offset ([dates recipe](recipes/dates-and-days.md)).
  `"weekday"`, `"weekday-short"`, `"weekday-narrow"`, `"month"`, and `"month-short"` print
  one standalone field in the table's locale (e.g. calendar headers).
  `formatDay(then, now, offset, "day")` names a day from `now` (`Today`, `Yesterday`, else
  the date; `"day-time"` adds the time, `"list"` is a list row's, as Mail's, and
  `"section"` a chat's day separator: a weekday within the week, else `Thu, Oct 15`).
- `formatTime`, `formatDate`, `formatDay` and `formatNumber` follow the strings table
  the app shows: with `strings/de.json` shown they print `26.09.2026`, `13:02`,
  `1.234,5` and `Heute`, and `setLocale` moves them with the text; the examples above
  are en-US, which an app with no tables or only English ones prints. Do not write a
  formatter of your own per language, and do not key one on `resolvedLocale`. A
  table's region is its formats' (`en-GB.json`, which may be `{}`, prints `26 Sep
  2026`); dates are Gregorian everywhere
  ([formatting by locale](contract-grammar.md#formatting-by-locale)).
- There is no general list append: add an item to
  resource-backed data in its source and answer the updated list (a mutation that
  `refreshes` the list's resource, or its own answer).
- The web's string and array methods are written as methods, with their names
  and meanings: `s.trim()`, `s.includes(q)`, `xs.filter(x => …)`, `n.toFixed(2)`,
  `xs.length`. The free spelling (`trim(s)`) is refused with the edit
  (`syntax-method-form`), and so is a method Contract lacks (`xs.reduce(…)`,
  `syntax-method-call`). The rest of the roster is functions: `first(xs)`,
  `round(n)`, `parseNumber(s)`, `formatNumber(…)`. There are no object
  literals, spreads, general lambdas, array indexing,
  assignment expressions, or JavaScript built-ins by implication.
- `fn label(done: bool): string = done ? "Done" : "Open"` is a function: parameters
  and the return type are explicit, after `:` (not `->`). Its body is one expression over
  its parameters and standard calls (including `performanceNow()`), without component-state
  capture or recursion. Pass an app value in; do not invent an ambient reference.
  Each called `fn` compiles once into the plan and is called by reference (uncalled
  `fn`s emit nothing). A call chain deeper than 33 levels, or whose execution enters
  more than 65,536 `fn` calls, is refused at build time (`lower-fn-depth`, `lower-fn-size`).
  Move shared work into a `derive`.
  A `fn` named like a standard function (`fn indexOf`) shadows it in every
  free call of the app, so a standard function added later never breaks an
  app that had the name first; an action or a host command keeps its own rule.
  A method call (`xs.indexOf(x)`) is always the built-in: calling one whose name
  the file also declares is refused (`syntax-method-shadowed`).
- Named arguments belong to component uses, record constructors,
  `t("key", placeholder=value)`, `empty(field=value)`, canvas `surface=` bindings,
  the commands `share(…)`, `scrollIntoView(…)`, `playSound(…)` and
  `stopSounds(…)`, and a native module's sources and sends
  (`showNotification(…)`). Every other function takes positional arguments.

For the full roster and special calls, see
[standard functions and intrinsics](contract-grammar.md#standard-functions-and-intrinsics).
For record behavior in a callback, use [records](../contract/corpus/records.contract)
and [the record tests](../contract/cli/tests/it/records.rs).

## State and action semantics

Action reads see the starting state. Writes commit together. They do not provide
imperative read-after-write visibility. Bind intermediate calculations with `let`:

```contract
component App
  state count = 0
  state doubled = 0
  action advance
    let next = count + 1
    count = next
    doubled = next * 2
  view
    button press=advance testId="advance"
      text `${count}/${doubled}` testId="result"
```

The first press yields `1/2`. Writing `doubled = count * 2` instead would use the
old count and yield `1/0`. The same snapshot rule applies inside nested branches
and to locals declared after a state assignment, and a derive read after the
action assigns its input is the starting state's derive. The compiler warns when
a state is read that way (`analyze-read-after-assign`), naming the line that
assigned the slot, but not when a derive is: read the local you assigned. It
also warns of a send and an assignment of one newest-wins mutation on one path
(`analyze-send-assigned`): the assignment forgets the request in flight and keeps
its value, whichever comes first, so a retry hides the old result while
`pending(m)` instead, and a logout sends through a mutation of its own.

A local is immutable, block-scoped, and visible only after its declaration. It
cannot shadow an in-scope name. Two disjoint arms may declare the same local name.
An action can assign only its own writable state/mutation slots, never a prop,
derive, resource value, or arbitrary record field. Replace a record with a copied
record. `send` targets a mutation owned by that component.

Permitted statements include assignment, `let`, `send`, `refresh`, `forget`, known
host commands, action calls, `if`/`else` (`else if c` is `else` around one nested `if`),
and option `match`. No loops: compute the list or value with `map`, `filter` or
`sum` and assign it once. No `return`: a value to compute is a `fn` or a derive.
The compiler
infers effects from the body, through its calls; `writes` is a refusal, not an
optional annotation. Use `symbols` when you need the inferred write set.

An action calls an action of its own component, an `action` prop or an injected
action by name with its parentheses (`play()`, `arrive(path)`; a bare `play` is not a
statement), anywhere a statement goes (LLP 1089). The call is
the callee's statements run where it stands, in the same commit: one rollback,
and the callee reads the state the action started with, as every statement does.
A name that is a host command stays the command. Never give an action, an `action`
prop or an inject a host command's name (`close`, `reload`, `setScheme`, `focus`, …)
if you will call it: the call is refused, `syntax-call-ambiguous`, so a host command
added later can't silently take it over. Binding such a name is allowed. A call gives no value; compute
values with `fn`. Write a repeated sequence once and call it:

```contract
component App
  state location = "/"
  state query = ""
  state sel = 0
  action arrive(path: string)
    location = path
    query = ""
    sel = 0
  action openItem(path: string)
    arrive(path)
  action goHome
    arrive("/")
  view
    column
      button press=openItem("/docs") testId="open"
        text location testId="where"
      button press=goHome testId="home"
        text "home"
```

Because the callee sees the starting state, a slot its caller assigned first
is stale behind the call, and the compiler warns of that read as it does in the
action's own body (`analyze-read-after-assign`, naming both frames): `sel = next`
then `follow()`, where `follow` reads `sel`. Pass the value it should see instead:
`follow(next)` for the new one, or a `let` bound before the assignment for the
old one. Two calls that each read and write one slot (`move(1, 0)` then
`move(0, 1)`) are named the same way: both read the starting cell, and the last
write wins. Calls in exclusive branches
(`if k == "ArrowUp" …` then `if k == "ArrowDown" …`) are separate paths.

A derive is not mutable storage, an async effect, or a timer. Derive cycles are
refused. Avoid unnecessary state that can be calculated from existing values.

### Window state and shared settings

Use `state conversation = "" persist window` for a selection that belongs to
one window. The browser keeps it in `sessionStorage`. Reloading the tab restores
it. Two frames of the app in one tab share it, and each shows the other's changes.
An independent tab or a link with `target="_blank"` starts fresh. A named
window with an opener initially receives a copy and then keeps its own values.
AppKit and UIKit restore the values when the system restores the window or scene.

On the Mac a named window reopens at the frame it was closed with, and a
`link href="#keys" target="other"` opens the window `other` at the current route with
the fragment, as a path does. There a mouse click on a link in a paragraph's text reads the
`target` written with the link.

### A remembered setting: `persist`

A root `state` that ends in `persist` is kept across launches (LLP 1116 D5), as
SwiftUI's `@AppStorage` or a React `useState` over `localStorage`:

```contract
component App
  state tipPercent = 18 persist
  state units = "C" persist
  action toggleUnits
    units = units == "C" ? "F" : "C"
  view
    button press=toggleUnits testId="units"
      text `${tipPercent}% · °${units}`
```

- Before the first frame the store is read: a kept value of the state's type
  replaces the initializer's. A missing one keeps the initializer's, and so does
  one of another shape (the state's type changed since), which `logs` names
  (`persisted state units: the stored value does not fit string: …`). When
  another open tab or window, running a release whose type differs, later
  stores such a value, this one keeps its own value and stores nothing until a
  commit changes the state.
- A state with no stored value at launch stays unstored until a commit that
  stands leaves it at another value within the limit, so a later release's new
  initializer reaches a person who never changed it. From then on every
  standing value is saved, a return to the initial value included (LLP 1018 D2).
- After a commit changes the state, a value within the limit is saved to the page's
  `localStorage`, the app's `UserDefaults` domain on Apple, or a file under the app's
  data directory on Linux, Windows and Android. Renaming the state forgets what was kept.
- `forget units` in an action removes the stored choice and restores the
  state's initial value in that commit, on every GUI host (LLP 1018 D2). Other open
  tabs or windows restore their own initial values when they see the key's
  removal, without writing them back. The terminal keeps no persisted state and
  refuses `forget` (`lower-forget-host`).
- A release JS web build uses `exact.app/<app-id>/state.<name>`, or
  `exact.app/<app-id>/state.#window.<name>` in `sessionStorage` for `persist window`.
  `setScheme` saves the colour scheme under `exact.app/<app-id>/state.#scheme`, and
  `setLocale` saves the chosen language under `exact.app/<app-id>/state.#locale`.
  Apps with the same ID on one origin share their stored settings. Set distinct
  `app.id` values to keep them separate. Without a manifest, the build resolves
  `com.exact.<name>` from the app selector. A path uses the selected directory's name.
  Values saved under the old release keys stay in storage. The app starts with its
  defaults when its new keys are empty.
- Small settings only: a number, string (an `enum<…>` too) or bool, or an option or
  list of one, at most 16 KB as JSON. A kept enum member a later version dropped is
  of another shape: the initializer's value stands. A longer value leaves the last stored value intact, and
  `logs` reports it once until it changes. `persist` on a record, a list of records
  or a state holding an action is `type-persist-type`: keep app data in a source.
  A child component's state is `type-persist-child`; a derive, `syntax-persist-derive`.
- Each authored test starts from an empty store, and its `reload` reads back what
  it kept. A drive with `--storage <name>` keeps persisted state in that store
  between drives (on the web, the next one passes `--keep-storage`; on a native host
  `--reset-storage` empties it); a drive without one starts from the declared values and keeps
  nothing past the drive. The recipe:
  [a remembered setting](recipes/persisted-setting.md).

### Editing a value: the field's contract

An `input` handler should update raw draft state on every edit so live search,
validation and button enablement follow typing. A text field fires `change` on
Enter or blur; its handler should normalize the draft. Use `submit` for explicit
submission.

Use a raw draft for a number, date fragment or other value with half-typed
states. This gives the editor three responsibilities:

- **while editing**, the field is bound to raw text in state that `input`
  always writes;
- **validation** reads the parsed value (`parseNumber`, a trim, a length) and
  shows a hint, without touching the text;
- **on commit** (`change`, which a text field fires on Enter and on blur), the
  action writes the accepted value and writes the normalized text back into the
  draft, which changes the binding and redraws the field.
  Since `change` also fires when an edited field loses focus, it is no
  "submit on Return": a form submitting on it submits on a tap away from the
  field (an eye, a "Forgot password?"). Submit on Return with `submit`, which
  runs on Return alone, after the commit (and never for an IME's Return).
  On iOS, Return in a field whose `enterkeyhint` is `next` moves the focus to the next
  field, unless the submit action already moved the focus (a `focus("id")` on another
  field or a `blur()`): then the focus stays where the action put it.

For a live filter, assign the accepted text in
`input`, including when it equals the previous value. For example:

```contract
component StockCount
  state digits = "40"
  action edit(v: string)
    digits = v.split("").filter(c => "0123456789".includes(c)).join("")
  view
    input value=digits input=edit inputmode="numeric" aria-label="Stock count"
```

Typing `a` between `4` and `0` leaves the caret between the two digits.
For a length cap alone, use `maxlength=3`. A conditional action that
skips the assignment on rejection leaves the rejected text visible. An
unconditional assignment of a parsed number erases a half-typed `-` or
`1.`. Assigning `v.trim()` removes a trailing space as it is typed.
Keep raw text in a draft and normalize on `change` when those
intermediate states matter.

```contract
component Quantity
  state count = 1
  state draft = "1"
  action edit(text: string)
    draft = text
  action commit(text: string)
    match parseNumber(text)
      case some(n)
        count = max(0, round(n))
        draft = `${max(0, round(n))}`
      case none
        draft = `${count}`
  view
    column gap=8
      input value=draft input=edit change=commit inputmode="numeric" aria-label="Quantity" testId="qty"
      text (match parseNumber(draft) { case some(n) => (n < 0 ? "Must be 0 or more" : ""), case none => "Enter a number" }) testId="qty-hint"
      text `Ordered: ${count}` testId="qty-count"
```

`type "qty" "-2"` leaves `-2` in the field with the hint; `type "qty" key
"Enter"` commits, and the field reads `0`. A checkbox bound to a resource's
field follows the same rule from the other side: it shows the resource's value,
so it snaps back until the save answers and the resource is read again (LLP 1102
§3.16).

## Composition and lifetime

The first component is the root. Each component use is `Name(prop=value, …)`.
Supply every declared prop exactly once; props have no defaults (pass `none` for
an option). An `action` prop or inject takes an action name or `action(args)` with
captured arguments; the eventual event payload is appended at invocation.
To choose between actions, pass one action that makes the choice in its body.
A conditional supplied as an action prop or inject, including through a derive,
is refused at the argument or provider binding.
A child derive that aliases an action name or captured call can supply either binding.
A derive of the root whose value is an action (`derive x = bump` or `derive x = b(1)`)
is refused at its line (`type-action-held`).

Value props and injects replace value reads only: beside `min: number`,
`min(4, 9)` still calls the function, in views and actions alike.
An `action` prop or inject named like an app `fn` is refused when an expression
in the component calls that name and inlining could substitute the action into
the call. Rename either declaration. Handler-only uses are allowed. An
expression's `match` or arrow binder protects its bound name; a view's `for`
or `match` binder does not protect call heads.

A derive supplies a value, even when its expression is a function call.
Beside `fn pick`, `derive pick = pick(1)` makes `${pick}` read that result;
`pick(5)` still calls the function.
States and device-fact resources also supply values only: beside `fn pick`,
`state pick = 7` makes `${pick}` read `7`, while `pick(5)` calls the function.
These names leave calls intact in derives, state initializers, actions and slot fills.

A child's action may call its `action` props and injected actions, with the
arguments after those captured where they were bound: the parent's action runs
in the same commit, and the child never writes the parent's state itself. A
swipe that decides, in the child, to tell its parent resets its own state, then
calls the prop last in an `if` arm:

```text
component Row
  props
    id: string
    archive: action
  state dx = 0
  action release(dy: number)
    dx = 0
    if dy > 120
      archive(id)
```

Children may hold state, derives, actions, resources, mutations and tasks
at bounded uses
([A feature's requests](#a-features-requests)). A child used under `for` owns row state keyed to that row's identity.
Stable keys matter when content is inserted, removed, filtered, or reordered.
A child's derive is compiled once per component use and evaluated at each read
in that instance's frame. A computed prop or inject argument shares that
representation. Each read uses the reader's list and call budgets and can
trap there. A literal stays inline, so the web compiler can fold
`size == "sm"` when a component takes the enum argument `size="sm"`.
A root derive evaluates
once per settlement, so put a calculation there when its result should be
shared across readers. Action-body reads, action calls and `fn` calls still
expand in place. The web build reports its entry's bytes and each component's
own plan instructions and compiled instance count. Shared bodies count per
use; a `for` is one compiled instance regardless of its runtime item count.


A root that has outgrown the 1,500-line cap keeps its members and moves them
into files by feature: `members "./composer.contract"` in its body, and in that
file a `members App` block of states, derives, resources, mutations, actions,
tasks and sequences. The program is the one-file program, and every file sees
every member; each file `use`s the shapes and `fn`s it calls
(`docs/contract-grammar.md`, "Components and actions").

A state cannot start from a resource, but a child's state can start from a prop.
So a form that edits a saved record is a child made once the record is in: the
source answers `loaded: true`, the placeholder says `false`, and the child's
states take the record's fields when it is made. The initializer runs once per
child: a later `draft` (a refresh, a normalized answer) does not reset the form,
and while a refresh is out `saved` keeps its value, so the editor stays.

A native host (and the wasm web target; the default JS target keeps none) can make
that child from a kept answer. When the data module is not ready at boot, a resource
whose source read device state (a file, a database, a secret, a watched topic) shows
the last answer the runner kept for it (asked with the same identifying
arguments, and at most 256 KiB counting them, 512 KiB for all of them together; `with` values are not counted), so
the form's states take those fields. A larger answer is not kept, and an older one
kept for the resource is forgotten, so a launch never shows an answer since replaced;
`logs` says `too big to keep` once, naming the resource and what to do. An
identifying argument that changes every launch (the launch's time or seed) never
matches the kept one: pass it after `with`, as `resource lib = library() with
time.epochAtZero`; the compiler and `logs` both say so. A source declared in
`app.contract` keeps no answer, as the launch asks it at boot, and neither does a
resource whose identifying arguments read a declared resource, which a launch
starts on its placeholder: pass such an argument after `with` when it does not
identify the answer. An identifying argument that differs from the kept one and
is `""` or `none`, or reads a device-state resource still on its placeholder (an
id an action sets once a session answers, a search field's empty query), is not
known yet: the kept answer waits, `logs` says so, and it shows once the arguments
reach the ones it was kept for, also after the data module is ready, unless an
answer for other arguments was kept in its place first. A known value that
differs means the kept answer is not used; `logs` names the argument and the
state or resource it reads, never an identifying value.
An answer that must never reach the device's storage (a one-time code, a message
shown once) ends its line with `transient`: `resource code = otp(request) as shape
Code transient`. It is never kept, a launch starts from its placeholder, and an
answer an earlier build kept is forgotten at the next launch. A stream's answer
describes this launch's connection: once the host holds a resource's stream (its
source answered with a `fetch` that has `exactStream`), none of its answers is
kept unless the resource ends with `keep`, and the answer kept for it before is
forgotten, so the next launch starts from its placeholder. The runner learns
that a resource streams only when its source asks for the stream, so an answer
kept before then (a one-shot answer, or an earlier build's) can show at a launch
until that moment. Give a status that starts work at launch an initial value
that starts none, as `else empty(status="connecting")`. An app with a Health,
contacts, calendar or photo-library grant keeps only the answers of resources marked
`keep`, the same last clause: `resource summary = readSummary() as shape Summary
keep`. The mark says the answer, and its identifying arguments, hold no data from
those stores; a resource read from a native module cannot take it. In such an app
the boot forgets every other kept answer, and one kept before the mark was added,
and `logs` names each resource whose kept answer the first frame shows. Where a
marked resource's ask calls native code, nothing is kept for it and `logs` says
`not kept` once, naming it. Without such a grant, `keep` lets a stream's answers
be kept as another resource's are, and keeps an `exactSurface` reader's record; it
changes nothing for other resources.
Keep a first screen's resources small and move their bulk into a resource the first
frame does not need. A write the resource does not hear about (a file or database save from
a mutation without `refreshes saved`, not a `store` write it reads) leaves that
answer behind: after a restart the form opens with the old fields and keeps them
when the fresh answer lands. Refresh the resource after each write, as below, or key
the child by a string or number from the answer (`for d in [saved] key=…`) so a
different answer makes it again.

```contract
shape Draft
  name: string
  loaded: bool

component App
  resource saved = loadDraft() as shape Draft else empty(name="", loaded=false)
  mutation stored as shape Draft refreshes saved
  action keep(name: string)
    send stored = saveDraft(name)
  view
    main
      if saved.loaded
        Editor(draft=saved, keep=keep)

component Editor
  props
    draft: Draft
    keep: action
  state name = draft.name
  action edit(value: string)
    name = value
  action save
    keep(name)
  view
    column
      input value=name input=edit aria-label="Name" testId="name"
      button "Save" press=save testId="save"
```

A component `provide` section lists `name = expr` or bare `name` entries. A
descendant declares `inject` with typed fields. The nearest provider in the
component-use chain wins and covers the providing component's whole view.
The old view wrapper `provide name = expr` is refused. Use a small wrapper
component if a subsection needs different values.

`slot` declares a receiving component's one content slot, and `children` places
the caller's nodes in its view. The fill keeps its caller's variables and
providers, not the receiving component's `provide` section. A `slot` section
may also list indented `name = expr` or bare `name` entries (read in the
receiving component's own scope) that fill matching `inject` fields of
components in that use's fill at any depth, without reaching the receiving
component's own view. An action listed under `slot` is typed from the receiving
component itself, never from a fill, so any parameter not inferred there must
declare its type. Using a component whose `slot` lists a name already supplied
there by a `provide` section or another component's `slot` is refused
(`syntax-slot-name-taken`), while nesting the same component reads the nearer
use. Do not invent named slots or render-function props.

### Compound parts and copied components

To share state across parts placed inside a slot without coupling sibling uses,
hold the state in the receiving component and list the value and action under
`slot` so each part reads them through `inject`; each use keeps independent
state. Alternatively, hold the state in the caller and pass the current value
and action to each part as props.

```contract
component App
  view
    ToggleGroup(label="Formatting")
      ToggleItem(value="bold", label="Bold")
      ToggleItem(value="italic", label="Italic")

component ToggleGroup
  props
    label: string
  state current = "bold"
  action select(v: string)
    current = v
  slot
    groupValue = current
    groupSelect = select
  view
    row role="group" aria-label=label gap=4
      children

component ToggleItem
  props
    value: string
    label: string
  inject
    groupValue: string
    groupSelect: action
  view
    button label aria-pressed=(groupValue == value) press=groupSelect(value)
```

If the app has an inline `theme`, [move it to the design file](#importing-a-shadcn-or-tailwind-theme)
before copying or importing tokens.

Copy the component's `.contract` file into your app and import its components
by relative path, for example `use ToggleGroup, ToggleItem from "./ui/toggle.contract"`.
Copy the token declarations the component uses and their dependencies from its
`.forma` file into the app's design file (`app.forma` by default), or
[import the tokens](#importing-a-shadcn-or-tailwind-theme) if it ships a stylesheet.
For any `data-*` attribute the compiler reports as
`bake-undeclared-data`, add its word without `data-` to the `data` array in
`app.json` (for example, `"data": ["state"]` for `data-state`).

Use `aria-pressed` for toggle state. The compiler reserves `data-pressed` for
the web host and reports `lower-data-word` on the attribute. When it checks
an app's `data-*` attributes against `app.json`, it reports `app-manifest`
for a reserved word such as `pressed` in the `data` array.

### One element shown in another place: `portal`

An `if` arm creates and destroys, and a key keeps a row only within its own
list, so declaring a playing video again in a detail screen restarts it. Write
it once, outside the screens, and name where it shows with `portal` (LLP
1013.002). The same element moves; its state, handlers and lifetime stay its
declaration's.

```contract
component App
  state open = false
  state alive = true
  action toggle
    open = not open
  view
    column
      button press=toggle
        text (open ? "Close" : "Open")
      box id="card-player" width=168 height=148
      box id="detail-player" width="100%" height=320
      if alive
        column portal=(open ? "detail-player" : "card-player")
          video "assets/motion.mp4" autoplay=true muted=true playsinline=true loop=true
```

- The destination is the first element with that `id` in declaration order in
  the app root. It must be a plain box (`box`, `view`, `column`, `row`, `spacer`,
  `main`, `section`, `article`, `aside`, `nav` or `footer` with no `role`,
  `navigationKey` or `popover`) that its parent lays out and not inside a
  `button`. A list's row, a
  table's part, a route's header item, a button's face, a dialog or a route
  can't receive content or move; the compiler refuses what it can prove.
- The element goes after the destination's own children. An empty value
  leaves it where it is written.
- With no destination (a missing id, its own descendant, a cycle, a box inside
  hidden content) it is alive but not shown: no space, no input, not in
  `tree`, journaled once. A muted autoplay video there pauses at its position
  and plays on from it when shown (Firefox keeps it playing).
- Its press, pointer-button, key and focus events bubble through where it is
  written, not where it is shown; hover and the painted hosts' pan, swipe and
  long press still follow where it is shown.
  Colours, `color-scheme` and modes come from where it is shown (on the web;
  native hosts still resolve design-token modes at the declaration).
- Removing the declaration removes it; a new one starts fresh.
- Hosts: the web, macOS, iOS and Android move the same element, and a playing
  video plays on through the move; Linux and Windows move it with no video
  decoder. A page the JS build renders ahead serves it where it is shown,
  and the browser adopts it in place. The reference's "A `portal` element
  on each host" has each host's table.
  `docs/recipes/keep-a-playing-video.md` is a card that opens into a detail;
  `apps/shared-elements`' Player and Flight screens show both forms.

Imports resolve local `.contract` declarations, with cycle and app-boundary
checks. Paths begin with `./` and cannot contain `..` segments. They do not load app logic or expand the available built-in function
roster. Compiler-owned router names exist only with a `routes` declaration.

### A feature's requests

A feature written as a child (a tab's screen, a pushed screen) owns its
resources as it owns its state: it declares them. Each instance asks for its
own after the render that makes it, and lets go when the render destroys it, so
an answer that arrives after a screen was popped changes nothing. A tab's root
screen lives for the session, hidden while another tab shows; a pushed screen
lives from the push to the pop.

Permission to ask is `when`, not visibility: a hidden instance's ungated
resource keeps its answer and asks again when its arguments change or it is
refreshed. Gate a tab's resource on its tab showing, by a prop the parent
passes:

```contract
routes nav
  tab today "/"
  tab history "/history"

component App
  view
    main
      for t in nav.tabs key=t.name
        column role="tabpanel" display=(nav.tab == t.name ? "flex" : "none")
          for e in t.stack key=e.id
            if e.name == "history"
              History(shown=(nav.tab == t.name))
            else
              text "Nothing logged yet."

component History
  props
    shown: bool
  state range = "week"
  resource days = days(range) when shown as shape string[] else empty()
  action reload
    refresh days
  view
    column
      button press=reload
        text "Reload"
      for d in days key=d
        text d
```

`days` asks nothing until the History tab first shows. While the tab is hidden it
is idle and keeps its last answer; when the tab shows again it is asked again,
and that answer shows until the new one lands (`current(days)` is false until
then). `refresh days` reaches only the instance whose action ran: two instances
ask, refresh and answer apart, even with equal arguments. A state initializer
does not read its own component's resources, nor, through a prop, those of a
component around it with no `if`, `match` or `for` between them
(`type-state-reads-request`); a derive or the view does.

A component may own a mutation the same way (LLP 1035.005.004 D6). Each
instance sends it on its own, with its own `pending`, failure, queue and answer,
and its `refreshes` names the component's own resources. Its `then` runs in the
instance that sent it and may call an action prop, which is how the answer
reaches the root: Shelf's `BookScreen` owns `mutation quoted … then detected`,
and `detected` calls `showQuote(lines)`, passed as `showQuote=showQuote(e.params.id)`.
Leaving the screen forgets what it sent: a reply after that changes nothing, its
`then` does not run, and a queued send not yet asked is dropped.

A component that owns a resource, mutation or task is used where its instances are
bounded: outside every region, under `if` and `match`, or in a row of
`stack(nav)`, `t.stack` or `nav.tabs`. Under any other `for`, or in a virtualized
`list`, it is refused (`type-child-resource`): declare the root's resource over
the list (`resource feeds = load(id) for id in ids key=id`) and pass each row its
answer, or declare the mutation in the root and pass each row an action that
sends it (`add=addWork`). Only the root declares a resource over a list, so a
screen that needs one request per element takes the root's list resource as a
prop.

A child's task runs in its instance's frame and ends
when that instance is destroyed. A hidden instance stays alive; gate its task
with `when active` if it should stop while hidden. Data two features read
belongs to the root, which passes it down; name its declarations with the
feature's prefix (`historyDays`), since the root and its members files share one
set of names.

#### Progressive tab traces

In the [iOS simulator recipe](recipes/progressive-tabs.md), the warm snapshot showed
Explore in `.state.slots.nav.tab`, rows ticket 4 in `.state.pending`, and both Stocks
answers in `.state.instances`. Use those fields for component-owned resources.
In this capture `.state.resourceStatus` reported a fallback while the rows were visible.

The warm Explore press committed epoch 6. The journal tied the rows 503 to ticket 4,
then recorded that rows kept its value and the failure update committed epoch 7.
The display-link samples covering those epochs had `seq` ranges `[6,6]` and `[7,7]`.
The first sample's `t` was 6,108.24 ms and the press was journaled at 6,126.14 ms.
Use the epoch to identify the batch. Subtracting those times cannot give tap-to-frame
latency. The frame's `apply` measures batch application and `commit` measures Core
Animation commit duration. The trace has no physical presentation timestamp for the tab.

In the ordered comparison before LLP 1162 §8 Q2, the rows 200 journal entry reported
`wall 623 ms; delivery wait 1020 ms`, where delivery wait measured the time from transport
completion to delivery behind history. Resource reads now deliver on completion, while
writes and mutations keep their order; `exactIndependentHttp` remains the opt-out for
requests that leave the ordered sequence altogether (including bypassing send barriers and
using the independent lane's budget). [Native HTTP scheduling](reference.md#what-a-data-module-can-use)

To capture a slow return in your own development app on a connected iPhone, tap with
four fingers and choose **Save Trace**: it has the session's journal and work. On the
Mac run `bun scripts/agent.mjs trace --phone <phone-UDID> --app <app-directory>` from
the Exact repo to copy that trace. For its frames, choose **Record Frames** first,
reproduce it, then choose **Record Frames** again to stop: the recording's trace is
saved and put on the clipboard as compact JSON, and the alert's **Share…** sends the
saved file to the Mac, where `bun scripts/agent.mjs trace <file> --json` reads it whole
(the default rendering skips a recording's segments and late frames); `trace --phone`
copies only Save Trace's. A build samples frames only while it records, as a production
bake does, unless the agent launched it under its clock.
The simulator can reach the Mac’s fixture at `127.0.0.1`. On a phone that address
reaches the phone itself.

**Linux and Chromium.**

On the same Mac, leave the fixture running in terminal A. If the simulator app is
still running, quit it from B with `xcrun simctl terminate "$sim" dev.exact.progressivetabs`.
In B at the repo root, run the ordered comparison on the headless Linux host.

```sh
app=docs/recipes/progressive-tabs
bun scripts/build-linux.mjs "$app"
bun scripts/agent.mjs linux --app "$app" 'tap compare' 'tap tab-explore' 'clock until state pending == [] within 60000' logs
```

An app's Linux host is the binary its `linux/` crate builds from `src/main.rs`. The build
refuses an app with none before Cargo runs and exits 1, with `<app> has no Linux host:
<crate> builds no binary from src/main.rs`. It also exits 1 if the build leaves that
binary missing.

While B waits, release both replies in A within 60 seconds. After both `Held` lines,
type `/rows/Stocks 200` and press Return, then `/history/Stocks 503` and Return.
The rows `fulfil` line in B gives its HTTP wall time and delivery wait behind history.

Browser fetch handles its own scheduling and ignores the native independence hint.
After the Linux drive exits, run `bun host/web/dev.mjs --app "$app"` in B and open the
printed URL in one Chromium tab. Click Explore and release the two Stocks 200s in A.
Click Home, then Explore. With both replies held, run
`await (await exact.attachReads())({op: 'state'})` in the browser console to read
the route, pending tickets and epoch. Release `/rows/Stocks 503` in A. When the rows
error appears, repeat the console read. Focus the page and press ⌥⇧T to save the
trace, then release `/history/Stocks 503` in A. In B stop the dev server with
Ctrl-C. Set `file` to the path the browser console printed and run
`bun scripts/agent.mjs trace "$file"`. The Chromium trace omits the state snapshot.
Match the epochs you read in the console to its frame callbacks’ `seq` ranges.

### Tabular numbers

Use `font-variant-numeric="tabular-nums"` for **numeric columns** and **values that
change in place**: prices in a ledger, timetable times, timers, scores, counters,
progress percentages and recalculated totals.

Use default spacing for prose, ordinary labels, static standalone statistics,
and fields merely accepting numbers. Choose by how the value is used, regardless
of its size or currency symbol: static columns need alignment, and updating
headlines need stable digits.

```contract
component App
  state balance = "$1,234.50"
  view
    text balance font-variant-numeric="tabular-nums"
```

Apply it to numeric text, keeping the platform font. It makes digits equal-width
without monospacing letters. Font support is required; unsupported fonts remain
unchanged. The property inherits. `normal` restores the font's default, which may
already be tabular; Exact does not accept `proportional-nums`.

Equal-width digits do not fix the whole value's width: `99` → `100`, signs,
precision, separators and units can still move content. Reserve space for the
formatted range when layout must stay still. Align numeric columns to a common
edge (usually right for left-to-right numbers), with consistent units and precision
where appropriate. Digits alone do not align decimals; do not pad with spaces or
misleading zeroes.

Supported for ordinary text on macOS, iOS, tvOS, Linux, Windows, Android and both
web targets, including prerendered pages, and for Android's native `input` and
`textarea`. Exceptions:

- **Terminal:** ordinary digits already occupy equal-width cells. Explicit
  `font-variant-numeric` settings are currently rejected.
- **Native buttons:** unsupported. Keep their typography; use separate `text`
  for a readout. This property also does not style Canvas/GPU drawing or native hatches.
- **Text wrapping around shapes on web:** a paragraph using `tabular-nums` skips
  Exact's wrapping along image or shape outlines and uses ordinary browser layout.
  Keep readouts separate from prose that needs this wrapping.

`exact:content` components set their own typography: `SummaryCard` uses tabular
digits for `value` and `detail`. Use `text` for a static statistic needing default
spacing.

Check the actual font, locale and host, including fallback digits, `11` → `88`,
`99` → `100` and large accessibility text. Widths can differ across hosts. Keep
locale-aware formatting and accessible labels. See
[a numeric readout](recipes/numeric-readout.md) for sizing.

### Rolling digits

`-exact-content-transition="numeric"` on a `text` rolls each digit that changed when
its string changes, as SwiftUI's numeric text does (LLP 1077 D15). When the number
rose, each new digit comes in from above as the old one leaves below; when it fell, it
comes in from below. Under `numeric-countdown` a new digit always comes in from below.
The host compares the number it drew last with the new one, so the app states no
direction and writes no animation.

```contract
component App
  state count = 124
  action add
    count = count + 1
  view
    column gap=12 padding=24
      text `${count}` font-variant-numeric="tabular-nums" -exact-content-transition="numeric" testId="count"
      button "Add" press=add testId="add"
```

Use it for a value that changes in place, with `tabular-nums` so that the digits which
stay keep their place. iOS, tvOS, Android, Linux and Windows roll each digit. macOS and
the web change the number in place, as every host does under Reduce Motion. Android,
Linux and Windows also change in place a paragraph of more than one line and
right-to-left text.

### Content components: `exact:content`

The platform answers the controls and the chrome; the app's own content is the
author's to design (LLP 1116.000 D3): a summary at the top, bars where numbers
compare, rows with a hierarchy, an empty state that says what to do.
`exact:content` is a built-in library of nine components that draw it with
nothing but roles (`-exact-secondary-background`, `-exact-secondary-label`,
`AccentColor`, the system hues, the text styles, symbols, the determinate
`progress`), so dark mode, Dynamic Type and the tint come with them:

```contract
use SummaryCard, StatBar, RingProgress, DoneMark, EmptyState, RowText from "exact:content"

shape Day
  key: string
  name: string
  ml: number

fn ml(n: number): string = `${formatNumber(n, "decimal")} ml`

component Water
  state total = 750
  state days = [Day(key="mon", name="Mon", ml=1800), Day(key="tue", name="Tue", ml=2250)]
  action drink
    total = total + 250
  view
    scroll height="100%" accent-color="-exact-system-teal"
      column gap=16 padding=16
        RingProgress(label="of 2,000 ml", value=ml(total), fraction=total / 2000, tint=none)
        SummaryCard(label="Today", value=ml(total), detail="of 2,000 ml", progress=some(total / 2000), symbol=some("symbol:activity"))
        for d in days key=d.key
          StatBar(label=d.name, value=ml(d.ml), fraction=d.ml / 2000, tint=none)
        row justify-content="space-between"
          for d in days key=d.key
            DoneMark(caption=d.name, done=d.ml >= 2000)
        if total == 0
          EmptyState(symbol="symbol:calendar", title="No water yet", message="Each glass you log adds to today.")
            button "Log a glass" press=drink buttonStyle="bordered-prominent"
        for d in days key=d.key
          RowText(title=d.name, detail="", value=some(ml(d.ml)))
```

| Component | Props | Draws |
| --- | --- | --- |
| `SummaryCard` | `label: string`, `value: string`, `detail: string`, `progress: option<number>`, `symbol: option<string>` | a card: the symbol and label, the value large in tabular figures, the detail beside it where the card is wide and under it where it is narrow, the fraction as `progress` |
| `StatBar` | `label: string`, `value: string`, `fraction: number`, `tint: option<string>` | the label and value (the value under the label where both do not fit) over a bar `fraction` (held to 0–1) of the width: the accent short of the goal, the system green at 1 or past it, `tint` (a colour role) when given; one `meter` to a reader |
| `RingProgress` | `label: string`, `value: string`, `fraction: number`, `tint: option<string>` | a ring filled `fraction` of the way round from the top, in the bar's colours over a grey track, the value large in its centre and the label under it, at the default body's sizes at every text size; 200 across, down to 120 in a narrower box; one `progressbar` to a reader |
| `DoneMark` | `caption: string`, `done: bool` | a filled check in the system green, or an empty circle in grey, with `caption` (short: a weekday; `""` for none) under it; one image to a reader, named by its caption and state ("Mon, done") |
| `EmptyState` | `symbol: string`, `title: string`, `message: string`; a slot | a centred symbol (none at the accessibility text sizes), the title as a heading, the message; the nodes indented under the use (your `button`) under them; a `scroll` where it is taller than its space (in a flex column, give the column `min-height=0`) |
| `RowText` | `title: string`, `detail: string`, `value: option<string>` | a title, a secondary line under it (`""` for none) and a trailing value in tabular figures (under them where they do not fit on one line): a grouped list `row`'s content, or any list's |
| `Badge` | `label: string`, `tint: option<string>` | a status in a word ("Full", "Cancelled") in a capsule, the caption style semibold, keeping its own size beside a title; `none` the neutral grey, `some("AccentColor")`, or a system hue under white ink (dark on the light hues: green, mint, teal, cyan, yellow, orange); Windows contrast themes use the system highlight/text pair for these tints; read as its text |
| `RoundButton` | `label: string`, `tint: option<string>`, `press: action`, `disabled: bool`, `testId: string` | the platform's own button as an 80-point circle (the Clock's Start, Stop, Lap): filled with `tint` (a role: `"AccentColor"`, `"-exact-system-red"`), ink the host picks for contrast; a light hue (green, mint, teal, cyan, yellow, orange) is the platform's tinted style, the hue on the hue at low opacity; `none` is the neutral grey with the label's ink; the title stays the default body size at every text size |
| `AnswerTile` | `label: string`, `status: string`, `press: action`, `testId: string` | a full-width tile for one answer, the label in the headline style; `status` `"idle"` (a neutral fill), `"selected"` (the accent's outline and checkmark), `"correct"` (the system green, dark ink, a check), `"wrong"` (the system red, white ink, a cross; in a Windows contrast theme both take the theme's `Highlight` fill and `HighlightText` ink, mark included, and the mark says which), `"dimmed"` (the rest, once told), or `"chosen"` (the person's own pick once told or closed: the selected look, disabled, so a closed poll still marks the vote while the rest dim); told, dimmed and chosen tiles are disabled; as a grouped list's row it is the list's cell on every host (`-exact-row-look`), the checkmark its accessory; a reader hears "Quito, correct" |

- Props have no defaults: pass `none` for an option. A symbol is an `image` source:
  a role (`"symbol:calendar"`) draws on every host, `"symbol:sf/<name>"` on Apple only.
- They are in the app's accent: `accent-color` on the root (or any ancestor) tints
  them as it tints the controls, on the web and iOS (macOS keeps the system accent,
  as AppKit does). A state is a second colour: progress
  short of its goal is the accent, a goal met (`fraction` 1 or more, a card's
  `progress` at 1) the system green, done against not done green against grey. A
  `tint` overrides it: a budget gone over passes `some("-exact-system-red")`, a
  breakdown whose bars are shares rather than goals passes `some("AccentColor")`.
- They draw no chrome, and two controls: `RoundButton` and `AnswerTile`, the
  emphasis a timer's or a quiz's screen needs, which paint on a `button` would
  make your own box. Any other action is your own `button`, beside a card or
  indented under `EmptyState`. Inset-grouped lists are for settings and forms; a
  content screen is a `scroll` of these.
- Each fills its container's width; arrange them with CSS. In a `flex-wrap="wrap"`
  row, `flex="1 1 320px"` puts a card beside the bars on a wide window and stacks
  them on a phone.
- The source is `contract/lib/content.contract`. To change one, copy it into the app.

## Data requests and side effects

Import a module's shared sources and sends from its interface package. A
platform's own names and types come from its implementation in both Contract
and TypeScript. Tracking consent, for example, is `@exact/tracking-consent/apple`:
elsewhere its status reads denied and unavailable, and its requests fail
`NotSupportedError` (LLP 1133.028 D12–D13).

An implementation import must name the implementation bound on the targets it
covers. An implicit replacement fails the bake; an explicit selection in
`app.json` makes the imported name use its declared default or refusal there.
The agent identifies an implementation's own name as
`<extension>.<name>#<import-path>` in `state.extensions` and `prefer extension`;
shared names keep `<extension>.<name>`.

`@exact/language-model` tools name functions in the data module's `tools`
export, as its own properties: a class's methods are its prototype's and are
not found. A handler receives the input object, `Store`, and `Storage`. Baking
checks literal declarations it can resolve in Contract and the data module's
runtime dependencies against that export and each declared input schema
(`language-model-tool-handler`). Type-only dependencies introduce no tools.
For Contract declarations, annotate `export const tools: LanguageModelTools`
with the generated type from `./app.contract.d.ts` to infer each handler's input.
Computed declarations, including objects that are mutated or escape to other
code, and a `tools` value whose type has only an index signature keep their
runtime checks.

`createLanguageModel` is the app's own foreground call on every target, since
a create may start the model's download: from a tool, a model's tool call (so
from a handler), a wake or the background it fails `NotAllowedError`. Those
callers may append to and clone a session the app made, and prompt it where
the platform generates for them (Android generates only in the foreground). On
the web a session's browser session is built again after an aborted or failed
reply, a failed append or an eviction, and only the app's own foreground
`prompt`, `promptStreaming` or `prewarmLanguageModel` builds it; another
caller's prompt that would have to fails `NotAllowedError`. A clone takes the
browser's own clone of a live session where the browser makes one, so any
caller may prompt it at once; any other clone waits for the app's call too.

Choose the mechanism from its lifetime:

| Requirement | Mechanism |
| --- | --- |
| Value follows query arguments | `resource result = source(args) as shape T` |
| One HTTP request read into a shape (a `GET`, a GraphQL query), with no data module | a `source` declared in `app.contract` ([Declared sources](#declared-sources)) |
| Source needs changing context while the same kept answer is suitable at boot | `resource result = source(identity) with context as shape T` |
| Ask nothing until a condition holds (nothing selected, a query too short, a page not open) | `resource result = source(args) when cond as shape T`: idle while `cond` is false, asked again, forced, when it turns true |
| Explicit command with a reply | `mutation reply as shape T`, then `send reply = source(args)` |
| Re-request current resource arguments | `refresh result` |
| Refresh reads around a mutation | `mutation … refreshes resourceA, resourceB` |
| Show a write before its reply (optimistic) | `refreshes` on the mutation, and the source's `overlay` |
| React once to a settled mutation | `mutation … then actionName` |
| Writes that must all land, in order | `mutation … queue`: one in flight, later sends wait their turn |
| Writes a person may repeat before the first answers: a rename, a save | `mutation … parallel`: every send asked at once, each reply lands |
| Run once after a delay, while a condition holds (a toast, a debounce) | `task … when cond` with `after(ms, action)` |
| Repeat while a condition holds (a game tick, a pulse) | `task … when cond` with `every(ms, action)` |
| Act when a sheet or route opens (scroll the chosen item into view, load its draft) | In the screen component: `task reveal when active key=id` with `change(reveal)`; pass its activity and entry id as props |
| Pending indicator | `pending(resourceOrMutationName)` |
| "Loading" for a new question, not for a refresh | `not current(resourceName)`: false while it shows its placeholder, an answer to other call arguments, or a value kept across `when`'s idleness; a refresh of the same arguments leaves it true |
| Resource request failed without an answer | `failed(resourceOrMutationName)` |
| Why it failed, to branch on or show | `failure(resourceOrMutationName)`: `none`, or `some({ code, message, reason })`, `code` a nonempty domain `reason` when supplied, otherwise one of `offline`, `timeout`, `refused`, `shape`, `storage`, `error`; `reason` the thrown error's string `reason` (such as an `OAuthError` or Snapback refusal code), else `""` |
| Initial resource fallback | `else empty(field=constant)`, or `else source(values)`. A pure source answers once at build. A source that draws entropy or reads a device fact answers synchronously once ready. |

A timer's step that reloads a resource runs the data module before the next frame, and
the frame waits for it: a module that rebuilds every row each second drops a frame of a
scrolling list each second, and `verify ios` says when the data module is in a late
frame's time. Rebuild only what the tick changed (keep last tick's rows, remake those
whose values moved), and leave out of the rows what the list does not show: a detail
screen's chart points belong to a resource the detail reads.

Resources read as their declared type. Mutations read as `option<T>` and start at
`none`, so a mutation's `T` is not itself an option. Do not treat a resource as an optional wrapper unless its declared type
itself is optional. A mutation reply is unwrapped with match.

An answer is held to its shape exactly: a field the shape does not declare, at any
depth, fails the resource as a thrown error does (TypeScript lets a spread such as
`{ ...row }` through). The view keeps its placeholder or last value and
`failed(x)` is true, so a banner on `failed` reads "unreachable" for what is a
shape mismatch: `state` names the field under `failed`, a CLI drive says so on
stderr, and a failing `expect` names it. Project a backend row onto the shape
field by field (`({ id: row.id, title: row.title })`).

`failure(x)` says why, for the view to branch on: `none` while `x` has not
failed, else `some` of a `Failure`, whose `code` is the nonempty domain `reason`, or the infrastructure class the same on every host (`docs/contract-grammar.md`), whose `message`
is the text `state.failed` shows (for a developer; it differs by host), and
whose `reason` is the string the source's error carried as `reason` (an
`OAuthError` or Snapback refusal code, for example), else `""`:

```contract
shape Item
  id: string

component Items
  resource items = loadItems() as shape Item[] else empty()
  derive banner = match failure(items) {
    case some(f) => f.code == "offline" ? "You're offline" : f.code == "shape" ? "This app needs an update" : "Couldn't load items",
    case none => ""
  }
  view
    column
      if banner != ""
        text banner testId="banner"
```

`offline`, `timeout`, `refused` and `storage` reach the view only when the
TypeScript module lets the `fetch` or storage rejection through (rethrows it, or
does not catch it): an error it makes of its own without a nonempty `reason`,
such as a plain `Error` thrown on an HTTP 500, is `error`. Its own error keeps
its `message`, and `failure(x).message` is that text. An error with a nonempty
string `reason` property exposes that string as both `failure(x).code` and
`failure(x).reason`; an empty `reason` (`""`) leaves `failure(x).reason` as `""`
and falls back to the infrastructure class (`error` for a source's own error).
`@exact/oauth`'s `OAuthError` sets `reason` to its `code` (`signed_out`,
`network`, `server` on a 500 from `provider.json()`, …), `@exact/convex`'s
`ConvexFailure` sets `reason` to `""` (Convex supplies no domain code, so
`failure(x).code` is `"error"`), and the snapback4 driver's `refused` throws a
server's refusal with its code there, so a query's `require … else NOT_MANAGER`
is `f.code == "NOT_MANAGER"` in the view. Mutations expose their latest admitted request failure too; a new send, assignment or success clears it. `bun scripts/agent.mjs web "fail fetch https://api…"` fails
those fetches as a lost connection, so the banner says "You're offline".

`with` takes one or more expressions, before `as shape`, and appends them to the
source's arguments. All arguments still trigger re-asks and identify live
requests. An eligible persisted answer admitted while the source is unready
at boot matches the call arguments alone; it can then stand while activation is
pending. Without `with`, every argument identifies that kept answer. Keep
account/tenant IDs and representation choices in the call, credentials below
the seam. Use `with` for a live event counter when an in-flight read should
land and the view should keep showing its answer during the follow-up.
Use `refresh` for an explicit reload or `refreshes` when a mutation changes
the resource. For a plain read, both force a new ask that joins nothing in flight. The default web JS target keeps no persisted resource answers
(LLP 1027.005).

Resource inputs are not asynchronous prerequisites, and HTTP request lanes do
not make resources depend on one another. A resource that reads another resource
uses its current displayed value; it does not wait for the upstream request to
succeed. While that request is pending, the value may be a retained answer, and
`not pending(upstream)` does not prove the latest request succeeded.

An authenticated source must await the app's shared current-session helper
before issuing its protected request. It must verify that the session authorizes
the principal named by the resource call. The helper and auth generation are app
code, not Exact APIs. The app must advance its auth generation and clear its
authorized principal whenever the principal changes or signs out. A request
that must belong to that auth attempt should take the generation as a resource
argument and return the principal and generation as fields in its answer. The
view should show private data only when both fields match the currently
authorized principal and generation. Checking only the owner cannot distinguish
signing into A, then B, then A again. A pending session resource, or one that is
merely not pending, does not prove authorization.

Before committing a refreshed session or shared owner-sensitive cache write,
recheck the generation at the commit point, including inside queued work. When
possible, partition persistent caches by owner so one owner's valid result can
still populate its cache after the view changes. If writes share a slot, guard
the commit by owner and auth generation. Do not suppress a valid per-owner cache
write only because another request became current. See the
[fetch/loading/error recipe](recipes/fetch-loading-error.md) for retained-answer
and owner-gating patterns. The [REST starter](patterns/rest/app.contract) uses
public development identities and does not implement an authenticated session
lifecycle.

The current request owns its answer; older replies cannot overwrite a newer
request. A newer send or an assignment drops a newest-wins mutation's in-flight
reply. It does not undo storage operations the source has already started; those
operations and any serialized storage chain behind them run to completion. Other
source work, such as a fetch, may be aborted when an answer is replaced (see the
[runtime reference](reference.md#what-a-data-module-can-use)).

The action sending a newest-wins mutation (neither `queue` nor `parallel`) must
not also assign its slot to `none`. Assignments commit after sends, so the reset
can discard the new reply even when it appears first. Keep the mutation for its
reply and hide an old error while `pending(added)`, as the [after-a-write
recipe](recipes/after-a-write.md) does. `none` means the slot contains no reply,
not that the write failed: use `failure(added)` for a request failure, and match
a shaped reply's `ok` or error for a domain refusal.

An action that sends one mutation twice on one path is refused
(`analyze-send-twice`) because the second send would forget the first reply, counting
the sends of the actions it calls. Every `if` is read as one that can run: two
sends are separate paths only as arms of one `if … else if … else` or `match`,
or in `if`s testing one unchanged name against different literals. A `match`
binder and an outer name it shadows are different values; testing them against
different literals does not make the paths separate. Send one
combined request, use a mutation per request, or declare the mutation `queue`
(LLP 1092) or `parallel` (LLP 1161.000). A
`queue` mutation (`mutation wrote as shape Ack queue then afterWrote`) keeps one
request in flight; every later send waits, in order, with the arguments it was
made with, and is asked after the reply before it and that reply's `then`, so
`then` runs once per reply, in send order. `pending(m)` is true while a send is
in flight or waits: send while it is pending, since `not pending(m)` means the
spinner is off, not that a send may be skipped. Assigning a queue's slot forgets
nothing — every reply still lands over it — so a mutation that must drop a late
reply (a session's sign-in) does not declare `queue`. At most 64 sends wait; the
65th refuses its action. On macOS, closing a window or quitting the app first
lets the session finish its queued sends, for up to five seconds, before it is
destroyed.

A `parallel` mutation (`mutation renamed as shape Ack parallel refreshes issues`)
asks every send when it is made, each its own request, and lands every reply in
whatever order they come: two renames, two saves of one form, two comments. A
reply lands in the slot unless a later send has already concluded, so a late
reply never overwrites a newer outcome; `failure(m)` shows a send's failure
unless a later send has already concluded, and an earlier send's success leaves
a later one's failure standing. `pending(m)` is true while any send is out, an
assignment forgets no request, at most 64 sends are in flight (the 65th refuses
its action), and it takes no `then` (`type-parallel-then`), since its replies
land in any order. Its source is called once per send, with several calls
outstanding: one that reads local storage, changes it and writes it back must
order its own work, or the mutation should be `queue`. Keep the default,
newest-wins, for a reply that must be droppable, such as a sign-in.

`refreshes` asks its resources again when the reply lands; a mutation the source
answers synchronously (without a request) has landed, so its resources are asked
in the sending commit. A send still in flight does not ask them; what it writes
shows before its reply only through the data module's `overlay`, if it exports
one (below). `then` runs in its own commit at the host's next clock advance.
Under the driver, a `then` an input arms runs before the input's reply.
A handler with one parameter receives the last admitted reply before it runs,
even if the slot has since changed. The mutation's answer type supplies the
parameter's type if you omit its annotation. With `queue`, each reply reaches
its own handler run in send order.
A parameterless handler reads the slot. A failure without an answer runs no
`then`. A `then` cannot send its own mutation. To repeat while a condition
holds, use a task.

A long poll (`/changes?since=…&wait=…`) is a stream too: add
`exactLongPoll: { cursor: 'since', from: 'seq' }` beside `exactStream`, and the
host asks again with each reply's cursor, skipping heartbeats and backing off
on failures (`docs/reference.md`, LLP 1016.000 D8). The ask replaces only the
cursor's pair (or appends it) and keeps every other query field as written,
empty fields included, on the web and natively. Re-read on each event with
`resource view = load() with live.seq`. If `load` returns the same single
plain HTTP request while a read is in flight, that reply lands with the newest arguments.
One ordinary read follows, however many events arrived during the first read.
An event during the follow-up earns another read after that reply.
Use revalidation or `no-store` if a cached response could hide the change.
A Rust source returning `Later(GET /state)` supports this rule. A plain
TypeScript `fetch` returns a separate promise on each ask and can still be
replaced mid-read. Keep a counter used only to signal freshness out of the
request. Putting it in the URL or a header makes each event replace the read.
If events arrive every 100 ms and reads take 200 ms, none lands until the
events stop. Uploads keep their once-per-identity record. A stream keeps its
existing rules for opening and replacing its transport.

A native app has 16 network stream slots. Long polls, event feeds, WebSockets, listeners and running uploads each use one. Use one poll carrying changes for all open documents. Desktop apps have 16 additional slots for streaming children.

On Android, Linux and Windows, fetch, transfers, WebSocket upgrades and remote images send a default
`User-Agent` of the form `<Name>/<version> (<OS>)`, such as `WeatherLight/2.3.4 (Android)`. It has no device model or
OS build. On Android 14 and later an `https` image is fetched by the platform, which sends its own. A `User-Agent` header the request sets wins. On Android, when the default network is replaced or lost, every
live WebSocket closes abnormally (code 1006, `wasClean` false), so a `close` handler can reconnect over the new path.

A bidirectional WebSocket uses a resource's TypeScript
`fetch(url, { exactStream(event, socket) { … } })` (LLP 1016.000 D7).
Keep the handle in module state by resource identity; after its `open` event,
a mutation source can call `socket.send(textOrBytes)` or `socket.close(code,
reason)`. The mapper may also send and close on its own socket while it
answers `open` or a `message` (a subscribe, an Ack per frame), with no
`fetch`. A mapper may be `async` (inflating a frame with `DecompressionStream`,
splitting a large parse with `await scheduler.yield()`): later frames wait for
it, in order; work a synchronous mapper leaves running has no turns of its own,
so return a promise (an `async` mapper) to give its yields host turns; after
its first `await` it sends as an answer's turn does
natively and cannot send on the web. Sends run after the commit that settles
the mutation or the frame stands, in order, and have bounded admission. A mutation's source that
sends answers now or with a promise, and cannot also `fetch` (whichever
comes second refuses it). A resource's answer may send its own
request on its module's socket and await the reply, with no timer, and so
may a mutation whose source answers with a promise: what each turn of it
sends goes out once the commit that ran that turn stands, and stays sent if
it is let go (on the web build a later turn has no commit of its own: what it
sends goes as the turn ends, once the commit that asked the answer stands).
Refreshing or removing the
resource invalidates the old handle. **TypeScript on the web JS target,
macOS, iOS and Linux**; the wasm target and Rust sources remain
receive-only. See
[the reference](reference.md#generate-typescript-data-source-types) for bounds and events.

A large response needs a parse that yields. On native hosts each turn of an
answer has 100 ms of its own (CPU) time by default: from its call, or from the `fetch` or
storage step it awaited, until it next awaits one. A turn over that is refused;
a resource keeps its value and is asked again twice before it fails, so a parse
that passes its tests on a 300 KB thread fails on a 1 MB one. An answer that has
written the store fails at once, since asking it again would repeat the write.
For an indivisible
call such as signing, `app.ts` can set one source’s budget with
`export const turnBudgets = { signOrder: 400 }` (100 to 1000 ms).
`await scheduler.yield()` (the web's [Prioritized Task
Scheduling](https://wicg.github.io/scheduling-apis/#dom-scheduler-yield)) ends
the turn, and the answer goes on in a new one with its own 100 ms. Yield every
few thousand items in a parse or tree walk:

```ts
type Node = { id: string; body: string };
type Post = { id: string; text: string };

export async function toPosts(nodes: Node[]): Promise<Post[]> {
  const posts: Post[] = [];
  for (let i = 0; i < nodes.length; i++) {
    if (i % 2000 === 1999) await scheduler.yield();
    posts.push({ id: nodes[i].id, text: nodes[i].body });
  }
  return posts;
}
```

The function that yields is `async`, and so is every caller that awaits it.
On the web the page has no such budget, and a yield lets it paint mid-parse.

### A TypeScript package for the data module

Use [`typescript.sources`](recipes/app-json.md#import-from-outside-the-app) in
`app.json` to import types or values from a directory outside the app.

Source capture skips dot directories at every depth in the app and in
`typescript.sources` mounts, including `backend/.elixir_ls/` and `server/.venv/`.
Keep source code outside those directories. Source symlinks remain refused.

A package whose runtime entry is TypeScript source must also provide declaration
files for the type check. This applies to installed packages and linked `file:`
or workspace dependencies, including packages outside the app folder. The checker
stages package manifests and `.d.ts`, `.d.mts` and `.d.cts` files; it does not stage
package source (LLP 1027 D5). The bundler captures runtime code separately.
The checker stages the declarations of every package that any `.ts` or `.js` file in
the app folder imports, whether or not `app.ts` reaches that file. Past 64 MiB the build
stops with `package declarations exceed 64 MiB` and names the three largest
packages, the package that reached each and the captured file that started it. Keep
a folder that is not the app's (such as a web page's source) outside the app folder,
or in a folder at the app's root whose name starts with a dot, which no capture reads.

For example, a package with `index.ts` and `index.d.ts` can export:

```json
{
  "name": "my-data-helper",
  "type": "module",
  "exports": {
    ".": { "types": "./index.d.ts", "default": "./index.ts" }
  }
}
```

Put `types` before `default`. Supply declarations for each imported subpath, and
make their imports resolve to declarations too. Keep declarations in step with
source: generate them with the package's own TypeScript configuration using
`declaration` and `emitDeclarationOnly`, or maintain them by hand for a small API.
A `module outside captured app` refusal naming a package's TypeScript source
means the checker reached source outside its stage; check that entry's declaration
export and its declaration imports. Moving the package into the app does not
supply the missing declarations.

### Declared sources

A source that is one HTTP request read into a shape is declared in the root
file, `app.contract`, and needs no data module (LLP 1162.001). Its lines are
`fetch()`'s ([the recipe](recipes/declared-source.md) has whole examples):

```contract
shape Current
  temperature_2m: number

source weather(latitude: number, longitude: number) as shape Current
  url "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}&current=temperature_2m"
  pointer "/current"

component App
  resource now = weather(52.52, 13.41) as shape Current
  view
    text `${now.temperature_2m}°`
```

| Line | Meaning |
| --- | --- |
| `url "…"` | Required. `{param}` is the argument as text (a `string`, `number` or `bool`), percent-encoded as RFC 6570 encodes it. The origin is written out before any `{…}`; a URL may be its origin alone, such as `"https://api.example.com"`. |
| `method "…"` | `GET` (the default), `POST`, `PUT`, `PATCH` or `DELETE`. |
| `header "Name" "value"` | One header. The value may name a parameter, `{param}`, and a secret the data module keeps, `{secret:name}`; a header the browser sets itself (`Cookie`, `Origin`, …) is refused. |
| `body json` | The parameters as one JSON object by name, `Content-Type: application/json`. |
| `graphql "…"` | A `POST` of `{"query": document, "variables": {param: value, …}}`; no `method` or `body` beside it. |
| `pointer "…"` | Where the answer is in the reply: an RFC 6901 JSON Pointer, `"/data/items"`; the whole reply when it is left out. |

- **The grant is the origin.** A declared source reaches its URL's origin and nothing
  else, on every host, with no `grants` line; an update that declares a new origin is a
  new binary, as a new grant is. A `{secret:name}` needs `secret.keep name` in the data
  module's grants; while the secret is absent nothing is sent and the resource fails
  with `refused`.
- **The answer is read field by field.** A field the shape doesn't declare is left out
  (unlike a data module's answer, which is held to its shape exactly), an absent or
  `null` `option` field is `none`, and anything else missing fails it with `shape`.
  Rename or compute in a `derive`.
- **A failure** is a TypeScript `fetch`'s that is let through: `offline`, `timeout` or
  `refused`, or `error` for a status outside 200–299, a reply that is not JSON, or a
  GraphQL `errors` (its first error's `extensions.code` is `failure(x).reason`).
- **Reads and writes.** A resource's request is a read: it overlaps others and a `GET`
  keeps the GET cache; `refresh` asks past it. A `send` to a declared source with
  another method, or a GraphQL mutation, is a write. Nothing is asked at build: a
  declared resource shows its `else`, or its shape's zero, until the launch's answer.
- **What stays in a data module:** token refresh, pagination across requests, offline
  queues and retries, an optimistic `overlay`, streams and sockets, uploads, form bodies,
  and an origin from `app.json`'s `env`. An app with both keeps `app.ts`, and with it
  the JavaScript engine on native hosts; an app whose sources are all declared has
  neither.

### Optimistic writes: the overlay

To show a write before its reply, the mutation declares `refreshes` and the data
module exports an `overlay`:

```contract
shape Item
  text: string

component List
  resource items = loadItems() as shape Item[]
  mutation added as shape Item refreshes items
  action add(text: string)
    send added = addItem(text)
  view
    column
      for item in items key=item.text
        text item.text
```

```ts
import type { Overlay } from './app.contract.d.ts';
type Item = { text: string };
export const overlay: Overlay = (source, args, answer, writes) => {
  if (source !== 'loadItems') return undefined;    // other resources show their answers
  const shown = [...(answer as Item[])];
  for (const w of writes) {
    if (w.source !== 'addItem') continue;
    const [text] = w.args as [string];
    if (shown.some(i => i.text === text)) continue; // the answer has it
    if (w.answered) w.keep();                       // the server has not caught up yet
    shown.push({ text });
  }
  return shown as never; // `Result<S>` cannot be narrowed from a generic `S`
};
```

From the send, derives and views read `items` as the overlay's value. Without an
overlay they read the answer, and the write shows only once a refreshed answer
has it. The runner calls `overlay` for each resource a write affects, with:

- `source` and `args`: the resource's source name and arguments. Resources can
  share a source with different arguments; check `args` when a write belongs to
  one of them.
- `answer`: the resource's current answer. Copy it rather than changing it.
- `writes`: the sends that affect it, in send order. Each has `id`, `mutation`
  (the mutation's name), `source` and `args` (the send's), `reply` once its reply
  has landed, and `answered`: its reply has landed and `answer` was asked after
  that, so `answer` should include it.

A write shows until the first answer asked after its reply landed. If that
answer does not include it yet (a server that is not read-after-write
consistent), call `keep()` on it to go on showing it. The runner does not ask
again on its own, so a kept write shows until a later answer (from `refresh`,
another write's reply, or new arguments) that the overlay does not keep it over.
Returning `undefined`, throwing, or returning a value outside the resource's
shape shows the answer and stops showing every answered write; the journal says
why for the last two.

A write that ends without landing stops showing in that commit, with no undo
code, and the resource is asked again: its reply fails, its wake expires, or a
newest-wins mutation's send is replaced by a newer send or an assignment to its
slot. If that ask fails, `failed(items)` is true and `items` keeps its last
answer. A `parallel` mutation's writes each show until their own reply and the
answer asked after it, and one's failure takes nothing else with it; the overlay
receives the writes that have landed, in the order they landed, then those still
out, in send order.

- The overlay runs synchronously inside the commit, so it cannot await, and it
  has no effects: `fetch`, storage, the store (`get` included), `native` and
  `crypto` (`crypto.getRandomValues()`, `crypto.randomUUID()` and every
  `crypto.subtle` call) refuse with an error naming the call, the same on every
  host: a call that returns a promise rejects, any other throws. The
  runner reuses its value while its inputs are unchanged, so compute it from
  them alone.
- Writes are not saved: after a relaunch or a reload only answers show, and a
  resource a write was showing in is asked again.
- A source whose module runs on a worker shows answers only, said once in the
  journal.
- A Rust source implements `DataSource::overlay`, returning
  `Ok(Some(Overlaid { value, keep }))`, or `Ok(None)` to show the answer.
- The agent's `state` shows what the overlay shows; `state.writes` lists the
  writes still showing, as `{ id, mutation, landed }`, when there are any.

A failed resource retains its value or placeholder, with `pending=false` and
`failed=true`. Argument changes, refresh, or successful answers clear the failure.
A domain error returned as a record is an answer and must be handled as data.

Infer the actual source interface from the Contract:

```sh
bun exact.mjs contract types app.contract -o app.contract.d.ts
bun exact.mjs contract rust app.contract -o /tmp/shapes.rs
```

Use those generated declarations with the existing TypeScript/Rust integration.
A mixed app imports `TypeScriptSources` and `TypeScriptAnswer` from
`app.contract.d.ts`; its `build_mixed_with` bake excludes Rust-owned providers.
Run `bun exact.mjs contract build app.contract` to generate and check that narrowed
declaration. Standalone `contract types` has no Rust roster; `Sources` always
describes the complete seam. See [the provider types](reference.md#generate-typescript-data-source-types).
Use [feature sources](recipes/feature-sources.md) to compose `app.ts`'s answer table from feature files.
A shape has no exported name in the `.d.ts`: name one by its source,
`type Recipe = Result<'recipe'>` (a list's element: `Result<'recipes'>[number]`;
an optional answer is `… | null`, so `NonNullable<Result<'find'>>`).
`app:/data`, `app:/cache` and `app:/tmp` exist on every host before a source
runs, so a file directly in one (`app:/data/notes.json`) needs no `mkdir`; a file
deeper down needs its folder first (`storage.fs.mkdir('app:/data/drafts')`, which
makes the folders above it too), or the write fails with `ENOENT`.
The [human guide's data-module section](contract-for-humans.md#writing-the-data-module)
has a complete `app.ts`: synchronous, `fetch` and SQLite sources, the grants
each needs (one per line: `['sqlite.open app:/data/books.db', 'net.fetch https://…'].join('\n')`;
`net.fetch` takes an `http` or `https` origin, `http://127.0.0.1:8080` too,
`net.fetch loopback` for a local helper process on any ephemeral port
(`127.0.0.0/8`, `[::1]`, or exact `localhost`, `http:` and `https:`, with no
`device.local-network` grant; `net.websocket loopback` does the same for `ws:`
and `wss:`, LLP 1016 D6), or a whole scheme, `net.fetch https:` (any host and
port, for a server the person names at run time; `net.websocket` takes `wss:` or
`ws:` the same way); on iOS
cleartext `http` reaches only a local host, and only with `app.json`'s
`host.ios.localNetworking` set, unless ATS is off (below); a device on the local
network the person names or the app finds is `net.fetch local-network` with
`device.local-network purpose.<key>`, whose text is the platform's prompt on macOS
and iOS ([recipe](recipes/local-network.md)); `net.fetch local-network`, `net.fetch
http:` and `net.fetch https:` never admit a literal cloud metadata address
(169.254.169.254, its IPv4-mapped form or `[fd00:ec2::254]`);
the app's own `http` to any other
host, such as a server the person types in, needs each Apple platform's
`appTransportSecurity` (`host.macos`, `host.ios`) set to
`{ "allowsArbitraryLoads": true }`, which turns ATS off for every connection the
app makes, frames included, and which App Store review asks the app to justify;
an `iframe` of `http://` from a named host, or such a sub-resource of the app's
own `assets/` page, needs `host.macos.appTransportSecurity` or
`host.ios.appTransportSecurity` set to `{ "allowsArbitraryLoadsInWebContent": true }`,
which relaxes web views only (ATS lets a local-network IP address or a `.local` name through
without it, LLP 1020.001 §4 Q6, though on an iPhone those also ask for Local
Network access; non-LAN IPs such as Tailscale `100.64.0.0/10` or public IPs are still blocked
over plain `http://` unless served over HTTPS or permitted in development with
`allowsArbitraryLoads`), and how to drive it with storage. The macOS driver launches the assembled app
bundle, so its ATS policy also applies during drives. A path grant covers its path and what is below
it, by whole names: `sqlite.open app:/data` covers `app:/data/inbox-amy.sqlite`,
`sqlite.open app:/data/inbox` does not. A refused open names the file it wanted
and the grant line that would admit it.
A line of `app.ts`'s grants that begins with the word `development` is a development
build's only: a production bake (`EXACT_UPDATE_TRUST=production`, which an Apple
`--archive` or `--release` and a deploy set) leaves it out, and any other keeps it
without the word (`development device.calls purpose.calls`, Harmony's test call,
LLP 1133.033 §13 question 4). Only the build's copy of `app.ts` changes, so the
module's own `grants` constant is the build's, and the app can hide what the line
serves (Harmony's `testCallBuild` source). A Rust data crate's `grants()` can't mark
a line yet: the bake refuses one (`grant-development`). The bake's own trailing word
on a development build's `local-network` line (LLP 1133.036 D5) is another thing.
A token, a password or a key the module keeps is a secret, not a file: grant
`secret.keep <name>` (one line per name, `secret.keep signal.token`) and use
`store.set(name, value)`, `store.get(name)` (a string, or `null`) and
`store.forget(name)` in an answer (LLP 1018). A write the answer makes after an
`await` stands, as a `localStorage` write does: every host keeps it whether
the answer rejects, answers outside its shape or the commit that asked is
refused, and the resources that read the name are asked again, a
failed one too. On native hosts the code after an `await` of an already settled
promise runs before the commit that asked ends; if that code reads a name the
commit wrote before the `await`, a refusal of the commit undoes all of that
turn's writes past that `await`.
A write before the answer's first `await` goes with the commit
that asked: it stands when the answer fails its resource, a failed reader of the
name stays failed, and a refusal of that commit undoes it. It is the Keychain on Apple; on the
web, the page's `localStorage`, readable by any script on that origin; on Linux,
unencrypted files in the app's data directory, retained across launches (an app
without an ID keeps them in memory). A drive keeps it, by default,
only in a named `--storage` store (`EXACT_STORE=real` gives an Apple drive, on a Mac, a simulator or a phone, the Keychain a normal launch reads).
When an Apple host cannot read a secret the session does not already hold (the iOS
Keychain before the device's first unlock), `store.get` and `store.has` throw `NotReadableError` and do not answer `null`
or `false`. They read the secret again after the device unlocks, and a `store.set` of
the name replaces the unreadable state.

A `store.set` or `store.forget` that changes a secret asks again only resources whose asks read that written secret name (`store.get`, `store.has`, `store.locked`) — never the writer's own answer, and never resources that only drew randomness or read files, SQLite, native calls, watched topics, or device facts (`exactHost()`, `exactProcess()`, `native.available`, `authCallback()`), though a separately linked Rust module across `logic/abi` or an unasked plan/page reader stays conservative until its read names are recorded. A synchronous write during an action leaves a failed reader's failure standing until its arguments change, `refresh`, or a reply writes that secret. On a native host, a write during an action or reply lets go those stale readers' requests in flight, whereas a write from a let-go request's kept continuation lets an ordinary in-flight request land before asking its reader again. For a plain secret, `store.set` of the value already kept asks nothing; writing a locked presence secret always advances the revision because the store does not hold its bytes. Keep in the store what answers share, such as a session token, write it only when it changes, and keep an answer's own cache in a file, a database, or its own `secret.keep` name.

**Web refresh and session tokens belong in an HttpOnly, Secure cookie set by the
app's server, which the page never reads.** Follow [web sign-in tokens and
sessions](recipes/web-sessions.md) for SameSite, credentialed fetch, CSRF, rotation
and logout, sharing the flow with native `secret.keep`. Inside an answer,
`exactHost()` returns `'web'` or `'native'` at run time; no per-build transport
setting is needed. Inside an answer, `exactProcess()` returns a frozen
`{ id: string }` for the current OS process natively (constant across
`deploy.activate: "immediate"` runtime replacements, dev reloads, OOM
retirements, and multiple windows in one process; fresh after a relaunch) or
the current browser document load on the web, letting crash marks distinguish
an in-process replacement from a process restart without clock arithmetic;
extensions and widgets run in separate OS processes and get their own `id`
(answers reading `exactProcess()` are never baked). This string store does not protect a web token from
injected scripts. See the browser's [cookie attributes](https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Set-Cookie).

A secret that only the person in front of the device may read (an account's token
behind Face ID) carries a policy on its line, `secret.keep token user-presence`
(`biometry-any`, `biometry-current-set`, `device-credential`), then `optional` when
the person chooses whether it is locked; the app grants `device.local-auth <purposeKey>`
and depends on `@exact/local-auth` (LLP 1133.010). Its value is never in the store:
`store.get` throws `InvalidAccessError` while it is locked, `await store.unlock(name,
{ reason })` shows the platform's sheet and answers the value, `store.has` and
`store.locked` say what is kept. `await store.protect(name)` turns an `optional` lock
on without a prompt on iOS, iPadOS, Android, and macOS builds provisioned for the
data-protection Keychain. It rejects without a prompt when locked secrets are unavailable.
For a switch that asks for confirmation, call `authenticate(reason=)` from
`@exact/local-auth` first and wait for it to succeed before calling `store.protect`.
The store's presence policy controls access to the secret.
`await store.unprotect(name, { reason })` shows the platform's sheet before turning
the lock off. A `store.unlock`, `protect` or `unprotect` call that the app aborts or lets go
leaves its name's queue and rejects with `AbortError`: a queued call never asks the person,
a withdrawn agent `presence` ticket ends as cancelled, and the next call on the name runs
at once. A call whose platform check has already started keeps its place until the platform
answers. `store.set` keeps every write in the name's state, a rotated token's too.
Keep the value out of every answer: an answer is kept and shown. The web keeps no
locked secret yet: a name that must be locked is refused there, by `store.keepKey` too (it rejects with `NotSupportedError` before it keeps anything), and
`localAuthStatus().presenceSecrets` is false. Under the agent the sheet is a
`presence` ticket (`tap @presence allow`, `cancel`, `fail`,
`lockout`, `invalidated`), after Face ID's `permission` ticket while it is `prompt`.
The compiler accepting a source call does not provide its implementation. Check
its arguments, declared result, grants, storage access, and bake-time behavior.
Keep generated output out of version control. Use app-local sources for domain
formatting or algorithms beyond the finite standard roster.

A bake runs initial data work and packages first-frame values. A first-frame
value is not the answer: every host asks the TypeScript module again at launch,
natively once it loads after first pixel, even a source with no arguments
(`logs`: `<resource> shows its build-time answer until its source answers`, then
`<resource> answered: …`). A resource with an argument (one after `with` too) made
from `exactTime()`, through a derive, another resource or a state an action
assigns it (or writes under a condition on the date), gets no first-frame value, since the bake's date is unknown: it shows
its placeholder until the module answers with the launch's date, so a task waiting
on `lib.loaded` never adopts an answer stamped at 1970. Don't pass the clock into a
source whose answer doesn't depend on it, or its first frame waits for the module:
format times in Contract (`formatTime(at, time.utcOffset, "short")`). A package
source (one an `exact.json` declares, such as `getBattery()`) answers for the
device, so the bake compiles no first-frame value for it, for a resource whose
argument, `when` gate or `for` list is made from it (directly, or through a
derive, another resource or a state that its initial value, an action, a task or
a mutation sets from it or under a condition on it), or for a resource under an
`if`, `match` or `for` it decides: each shows its placeholder until it answers on
the device. On Linux, Windows and Android, a source whose package that host does
not implement routes to its `substitute` at launch instead, which answers,
refuses or waits as it declares. A `send` an action
makes before the module loads (a
document opened at launch) waits for it, `pending` meanwhile (`logs`: `send <name>:
waits until the data source is ready`). Live requests run after that under host scheduling. Do not assume a secret store, disk database,
or authenticated network session is available while baking. See
[the data-module reference](reference.md#generate-typescript-data-source-types).

## Sign-in providers (`@exact/oauth`)

The `oauth` recipe is the code; this is each provider's configuration, as its
documentation requires (LLP 1146; the IDs are `packages/oauth/test/PROVIDERS.md`'s).

| Provider | Configuration |
|---|---|
| Google | `issuer: 'https://accounts.google.com'`, `issuerAliases: ['accounts.google.com']` (GOOG-2), `authorizationParams: { access_type: 'offline', prompt: 'consent' }` for a refresh token (GOOG-8). Grant `net.fetch https://oauth2.googleapis.com`, its token endpoint's origin (GOOG-1). An iOS client's callback is its reversed client ID, `com.googleusercontent.apps.<id>:/oauth2redirect` (GOOG-5); a desktop or web client needs its `clientSecret`, which is not secret (GOOG-4) |
| Microsoft Entra ID | `issuer: 'https://login.microsoftonline.com/common/v2.0'`, `issuerTemplate: true` (ENTRA-1), `offline_access` in `scopes`. Register the callback as "Mobile and desktop"; send no `clientSecret` (ENTRA-3). A web build's callback is registered as "Single-page application" (ENTRA-4) |
| Auth0 | `issuer: 'https://<tenant>.auth0.com/'`, the tenant's domain with a trailing slash (AUTH0-1); `offline_access`, with "Allow Offline Access" on the API (AUTH0-3); `authorizationParams: { audience }` for an API's token. With rotation's overlap period on, `retryLostRefresh: true` |
| Okta | `issuer`: the authorization server's issuer, `https://<org>.okta.com/oauth2/default` (OKTA-1); `offline_access` (OKTA-4); `retryLostRefresh: true` while refresh tokens rotate with a grace period (OKTA-6) |
| OneLogin | `issuer: 'https://<subdomain>.onelogin.com/oidc/2'` (ONELOGIN-1); no `offline_access`, which it refuses (ONELOGIN-2); `endedErrors: [{ error: 'invalid_request', status: 401 }]` (ONELOGIN-4) |
| GitHub | `endpoints: { authorization: 'https://github.com/login/oauth/authorize', token: 'https://github.com/login/oauth/access_token' }`, no `openid` (GH-1), `clientSecret` (GH-7), `commaScopes: true` (GH-5), `endedErrors: ['bad_refresh_token']` (GH-4). Its token endpoint does not answer a browser, so a web build needs a server (GH-8) |
| Salesforce | `issuer: 'https://login.salesforce.com'`, the `refresh_token` scope (SF-14); it sends no `expires_in`, so the expiry is learned from a 401 (SF-1) |
| Amazon Cognito | the endpoints are on the user pool's domain, not the issuer's: grant both origins (COGNITO-1) |
| ForgeRock (PingAM) | `issuer`: the realm's, `…/oauth2/realms/root/realms/<realm>`, as its discovery document names it. An app with its own sign-in screens answers the authentication tree (FR-1), then passes `signIn` an `authorize` that POSTs the authorization request with the SSO token (FR-2; below), natively only. A gateway that answers 403 for an expired access token: `expiredStatus: [401, 403]` (FR-4) |
| Sign in with Apple | not supported: its token exchange needs a server-signed client secret |

`signOut` forgets and revokes the session, but the browser keeps the
provider's own sign-in, so the next sign-in returns as the same account
without showing a page. To let the person choose another account,
`signOut(store, { endSession: true })` also opens the provider's end-session
endpoint (OpenID Connect RP-Initiated Logout 1.0): send it from a press,
register the callback as a post-logout redirect URI, and set
`logoutRedirectParam` for a provider that does not call that parameter
`post_logout_redirect_uri`. A browser step that does not finish still signs
out, answered `ok` with code `end_session` and a sentence in `error`. A later
end-session press retries that provider logout. The web reserves a blank
provider window synchronously at the press, then navigates it after sign-out
takes the session under its store lease and constructs the logout URL. Its
ID-token hint and revocation therefore always name the same login without
losing the press's browser activation. Until the provider logout succeeds or
a new sign-in replaces it, the store retains its endpoint and ID token under
the same secret lease; the app remains signed out. Entra and Cognito may
return from logout without `state`. A successful logout return carries no
`code`, `error`, `id_token` or `access_token` in its query or fragment. Its
state, when present, must occur once and match the request.
On Android and in the runner, a matching state addresses the return; a
sign-in takes a sign-in answer before a logout sharing its state. A return
without state and without a sign-in answer goes to the oldest logout at that
callback, whoever else waits; one without state that carries a sign-in answer
goes to nobody. On the web, the
logout's own popup addresses its return through its opener. Before navigating,
the glue also puts a fresh random identity in that popup's `sessionStorage`;
the callback reads and removes it. After severance, that identity addresses
the return to the live logout holding it. An addressed logout return carrying
a sign-in answer fails immediately with 502. An unaddressed broadcast carrying
a sign-in answer completes no logout, even if its state matches. No tab takes
a shared lock or reads another tab's state.
A request still held at the ten-minute bound answers 499 once, whether its
timer or a late return arrives first.

Revocation runs inside the same lease that removes the credential, before the
provider browser opens. Each token request has a 60-second host deadline, so
sign-in, refresh and another sign-out for the same key wait behind it. No reply,
a timeout, 429 or 5xx leaves the token for the next sign-out in the same data
module runtime; any other reply clears it. This is best effort: there is no
background retry and the debt is not stored in the secret, so a reload, restart
or runtime replacement ends those retries. Another browser tab may revoke the
same token again; RFC 7009 treats that as success. Recovery from an interrupted
secret update remains fail-closed and removes the whole secret, which can also
discard a retained provider-logout hint.

A `provider.fetch` or `provider.json` request that gets a 401 after the person signed
out, or signed in again, is not sent again. It throws `OAuthError` with code
`signed_out`, or `session_changed` when a new sign-in has replaced the one that sent
it. A new sign-in as the same account counts too. Every `OAuthError` also sets
`reason` to its `code`, so a resource or mutation source that throws it exposes a
nonempty `code` as `failure(x).code` and `failure(x).reason` (an empty `code` falls
back to `failure(x).code == "error"`).

Every option, with what it does, is in `@exact/oauth`'s `index.d.ts`.

**Tokens outside HTTP.**

Use `provider.accessToken(store)` in data code when the intended API takes
its access token somewhere `provider.fetch` cannot reach: a third-party SDK,
or a message after a WebSocket opens, on a host whose mapper receives a
socket handle. Prefer `provider.fetch` for HTTP requests. An OpenID Connect
service such as Convex instead takes `provider.idToken(store)`, with that
service configured to trust the issuer and audience. An ID token is not an
API access token.

Like `idToken`, `accessToken` synchronously answers what the store holds now,
or `null` when signed out. It reads no clock and makes no refresh of its own.
When the service reports expiry (a socket's authentication failure or an SDK's
error), await `provider.refresh(store)`, check its `ok`, and ask for the token
again. This uses the same refresh as `provider.fetch` after an API refusal;
concurrent callers refreshing the same held token make one refresh. A failed
refresh that keeps the session leaves the old token; one that ends it leaves
`null`. Handle the failure before attempting authentication again.

Both tokens are credentials. Keep them in data code; never return them in
a Contract answer, put them in state, or log them. Answers are kept and
shown by the agent. The return types warn about this in their documentation;
they are ordinary strings, with no compiler warning or runtime filter that
prevents a credential from entering an answer (LLP 1018 D5).

With a token in hand, the caller owns where and how it is sent:

- Send it only to the API it was issued for, over an encrypted connection.
  `provider.fetch` checks the destination against `apis`; the getter cannot
  check what the caller or SDK does with the returned string.
- Never put it in a URL. [RFC 9700 §4.3.2](https://www.rfc-editor.org/rfc/rfc9700.html#section-4.3.2)
  prohibits passing access tokens by the URI query method described in
  [RFC 6750 §2.3](https://www.rfc-editor.org/rfc/rfc6750.html#section-2.3).
- Ask for the token again when authenticating or reconnecting. Do not hold
  a copy across a refresh or sign-out. The caller handles the service's
  authentication failure and reconnect protocol. `provider.fetch` still refuses
  `ws:` and `wss:`.

If the API requires a credential on the handshake URL, it refuses an
unauthenticated upgrade before `open`; a first message cannot authenticate it.
Use the ticket exchange:
call `provider.fetch(store, url, { method: "POST" })` over HTTPS for a short-lived,
single-use ticket, then open
`fetch('wss://…?ticket=…', { exactStream })` synchronously in a fresh source call.
Keep the ticket in data code and obtain a new one for each reconnect. See the
[socket-ticket recipe](recipes/socket-ticket.md).

The following excerpt is only for an API that accepts the upgrade without a
credential, then accepts an `authenticate` message and reports expiry with
`token_expired`. It needs a mapper with a usable socket handle: worker-placed
TypeScript sources and the web's wasm target do not support this send path
(see `docs/reference.md`, socket sending). The app has checked that
`wss://api.example.com/live` is the intended API and granted `net.websocket`
for it. Add these sources to the app's `Sources` object:

```ts
live: (_args, store) => {
  let expired = false;
  return fetch('wss://api.example.com/live', {
    exactStream(event, socket) {
      if (event.type === 'open') {
        const token = provider.accessToken(store);
        if (token) socket.send(JSON.stringify({ type: 'authenticate', token }));
      }
      if (event.type === 'message' && event.data === 'token_expired') expired = true;
      return { expired };
    },
  });
},
renew: async (_args, store) => await provider.refresh(store),
```

When `live.expired` becomes true, the app sends the `renew` mutation. After
its successful answer, it refreshes the `live` resource to reconnect; the
next `open` asks for the token again and sends it as the first message.
The token never enters the URL, subprotocols or a Contract answer. Adapt the
message and refusal handling to the service; do not retry indefinitely.

**Development identity servers.** `issuer`, every `endpoints` URL and each
`apis` origin require HTTPS, except loopback (`localhost`, `127.0.0.1` or
`[::1]`). A refusal names the option, such as `endpoints.token` or `apis[2]`.
For a phone reaching your Mac over the LAN, serve the identity server and API
through HTTPS with a certificate the phone trusts, or an HTTPS tunnel. A
simulator can use the Mac's loopback server. Development builds keep this
HTTPS rule; they have no insecure-origin switch.

**Parameters chosen at the press.** Keep provider defaults in
`authorizationParams`; pass a login hint, connection or account-choice prompt
with the sign-in itself:

```ts
provider.signIn(store, { params: { login_hint: email, prompt: 'select_account' } });
```

`params` overrides those defaults for this request alone, including when
`authorize` sends it. The package still opens a prepared browser request
before awaiting anything. Both parameter maps refuse `response_type`,
`client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`,
`code_challenge_method`, `nonce` and `max_age` with `TypeError`; the package
sets those fields or cannot validate what they ask for.

With `openid`, `signIn(store, { nonce })` sends an app-chosen, non-empty string
and checks the ID token against that exact value. Use a fresh value for each
sign-in. Omit it to let the package generate one. The option applies only to
that press, for a browser sign-in or `authorize`; raw parameter maps still
refuse `nonce`.

For flows the package does not cover, data code may use `openAuthSession`
and `authCallback` directly; their public declarations and rejection statuses
are in the generated `app.d.ts`. A callback must carry exactly one `state`
across its query and fragment, equal to the nonempty value supplied to
`openAuthSession`; duplicates are refused, including one in each. The full URL
returns to data code unchanged, including fragment parameters such as
`id_token` ([OIDC fragment responses](https://openid.net/specs/openid-connect-core-1_0.html#ImplicitAuthResponse)). Keep callback URLs
in data code: they can contain credentials.

On the web, closing the sign-in popup is not reported as cancellation:
a provider's Cross-Origin-Opener-Policy can make an open popup appear closed.
The session waits for its callback, supersession, or a ten-minute bound (499
`cancelled`). Returning focus to the app does not end it. A new sign-in on the
same request target supersedes the previous one. Offer an enabled Cancel while
sign-in is pending: assigning `signed = none` to the mutation holding the
sign-in releases its request and clears `pending(signed)`, so the person can
retry at once. See `apps/auth-fixture/app.contract`.

**An app's own sign-in screens.** A provider that lets an app sign the person
in with its own screens (ForgeRock's authentication trees) still issues an
authorization code. The app sends the authorization request as the provider
documents and answers where it was redirected; the package checks it and does
the rest. The source that answers the tree's last step keeps its SSO token in
the module and answers only that the tree is done: an answer is kept and
shown, and whoever holds the token can sign in as the person.

```ts
let sso = '';  // the tree's SSO token, set by the source that answers its last step
const sources: Sources = {
  signIn: (_a, store) => {
    const token = sso;
    sso = '';
    return provider.signIn(store, {
      authorize: async ({ endpoint, params, fetch }) => {
        const reply = await fetch(endpoint, { method: 'POST', redirect: 'manual',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded', Cookie: `iPlanetDirectoryPro=${token}` },
          body: new URLSearchParams({ ...params, csrf: token, decision: 'allow' }).toString() });
        return reply.headers.get('Location') ?? '';
      },
    });
  },
};
```

This sign-in runs natively. On the web, the browser answers `redirect:
'manual'` with no status or headers (Fetch's opaque redirect) and drops a
`Cookie` an app sets, so a web build needs a server to send the authorization
request, as GitHub's needs one for its token exchange (GH-8). Grant no
`auth.session` or `auth.callback`, and set `callback` to the redirect URI the
provider registered. Send with the `fetch` that `authorize` is given, the
package's transport, and throw an `OAuthError` to say why sign-in failed,
giving it the failing reply's status. `claims(store)` reads the ID token's
claims, for an API that wants one of them in a header; the `log` option hears
what the session did, with no token in it, for a diagnostics screen; the
`fetch` option carries every request the package makes, for a demo whose
server is in the app.

**Testing against a fake provider.** Name `<exact2>/packages/oauth/test/fixture.ts`
as the app's server in `app.json` (`"commands": {"server": ["bun", "<exact2>/packages/oauth/test/fixture.ts", "--port", "4400"]}`,
`"server": {"database": false}`). Its profiles (`spec`, `google`, `entra`, `auth0`,
`okta`, `onelogin`, `github`, `salesforce`, `forgerock`) behave as those providers do. The
issuer is `http://127.0.0.1:4400/p/<profile>`, except Entra's
`…/p/entra/common/v2.0`, Auth0's `…/p/auth0/` and OneLogin's
`…/p/onelogin/oidc/2`. Google's token endpoint is on the next port, `4401`:
grant it too. GitHub has no discovery: its `endpoints` are `…/p/github/authorize`
and `…/p/github/token`. `GET /p/<profile>/api/me` answers the person.
ForgeRock's tree is `POST /p/forgerock/json/authenticate` (the person is
`ada@example.com`, password `lovelace`), and its API answers 403 for an expired
access token.
`authorize` completes the held sign-in against the fixture;
`authorize cancel` cancels it. `request POST "/control"` changes what the
fixture does next: `{"action": "expire-access", "profile": "spec"}`, and
`revoke`, `fail-token`, `hold-token` (then `{"action": "await", "held": 1}`
returns once the app's token request is held, and `release-token` lets it
go), `deny-authorize`; `fixture.ts`'s `control` lists them all.

To open a fresh test already signed in, configure the app's provider with the
local fixture's `/p/spec` issuer. Give `signed-in` the provider's plain
`secret.keep` name, its `clientId`, and the test person's `sub`. The fixture
completes the code exchange before launch. The first data read, a token refresh
and a relaunch all see the same person. Signing out clears the test's session.

```contract-test
test "opens the reader's profile"
  signed-in "oauth.spec" {"clientId":"client-spec","sub":"reader-2","name":"Grace Hopper"}
  answer fetch "http://127.0.0.1:4400/p/spec/api/me" with 200 {"name":"Offline reader"}
  expect text "status" == "Signed in"
  expect text "name" == "Offline reader"
```

`name` defaults to `sub`, and `email` defaults to the empty string. The
fixture generates a bearer token. Give `token` a test value to choose the
first bearer, for example `"token":"reader-2-test"`. The fixture refuses a
value it already issued until reset. To exercise the sign-in button and the
callback itself, start signed out, tap the button and use `authorize`.

### HTTPS callbacks

For a backend that accepts only HTTPS return URLs, declare
`auth.callback https://app.example/auth/return` instead of the custom-scheme
callback. Register that URL with the backend. Apple uses
[`ASWebAuthenticationSession.Callback.https`](https://developer.apple.com/documentation/authenticationservices/aswebauthenticationsession/callback/https(host:path:));
it requires iOS 17.4 or macOS 14.4. Android uses an
[Auth Tab](https://developer.chrome.com/docs/android/custom-tabs/guide-auth-tab)
when Exact can target a supporting browser before launch (the default or sole
available browser), otherwise a browser returning through a verified App Link on
exactly `/auth/return` (a browser chooser included). HTTP loopback remains unavailable
on Android.

Serve the domain associations over HTTPS at the origin root, without redirects:

- `/.well-known/apple-app-site-association` needs
  `{"webcredentials":{"apps":["PREFIX.com.example.app"]}}` listing each build's
  signed application identifier (`application-identifier` on iOS,
  `com.apple.application-identifier` on macOS): `<App ID prefix>.<bundle id>`
  for signed device and macOS builds (the provisioning profile's App ID prefix,
  usually `host.ios.team`) and `SIMULATORX.<bundle id>` for iOS simulator
  builds, even when `host.ios.team` is set. The generated file below lists only
  `<host.ios.team>.<base bundle id>`, so add `SIMULATORX.<bundle id>` for iOS
  simulators, use the profile's prefix when it differs from `host.ios.team`,
  and list a variant's signed application identifier on any domain intended to
  support that variant. The bake derives the matching
  `webcredentials:app.example` entitlement from the callback grant. On macOS,
  signing it requires a provisioning profile that allows Associated Domains.
  A development build without one reports the missing association; a release
  build refuses to ship without it.
  Debuggable builds append `?mode=developer` to each derived `webcredentials:`
  entry so Apple fetches the file from the domain directly. Enable Associated
  Domains Development on the test device ([Apple's setup](https://developer.apple.com/documentation/xcode/supporting-associated-domains)).
- `/.well-known/assetlinks.json` needs a `delegate_permission/common.handle_all_urls`
  statement naming the Android package and its signing certificates' SHA-256
  fingerprints. Put the fingerprints in `host.android.certificates` in `app.json`;
  include each signing identity used to install the app, including Play App Signing.

With `app.origin` set to this origin and `host.ios.team` set, the web build writes
these files into `.well-known/`, and deploy publishes them with the web root.
For a callback on another origin, the build prints the files that domain must
serve, merging any passkey and navigation entries into the same documents.
Keep `.well-known/` at the origin root when the site has a base path.
`handle_links` controls ordinary navigation and is not needed for auth callbacks.
On Android 11 and earlier, one unverified navigation or callback host prevents
verification of every App Link; the build names the hosts when more than one is registered.
Reserve `/.exact/auth/callback` for the web popup; use a different path for the
native callback so an installed app does not intercept the web sign-in.
Apple returns `502` with its reason when the app is not associated with the
callback domain. A session that starts has not yet proved callback delivery;
check the return in a signed app with the domain's association file published.

### Web sign-in callback

Grant the deployed site's exact `auth.callback https://app.example/.exact/auth/callback`
and register it with the provider. A loopback development page grants its own
callback automatically; deployment has no such exception.

Where a provider already has another redirect URI registered, set
`host.web.authCallback` in `app.json` to its path, for example `"/oauth/callback"`:
`authCallback()` on the web is then `https://app.example/oauth/callback`, the JS web
build writes the page there, and the grant names that URL. The path takes no file
extension and lies outside `/assets`, `/deck`, `/.exact`, `/__dev` and `/__exact`; the
build refuses one an app route matches or lies under, since the page would hide the
route, and one at or under a file the build writes. The wasm target and a site with a
`host.web.base` keep `/.exact/auth/callback`. Natively the path stays in the browser,
as `/.exact/auth/callback` does: no App Link, associated domain or association file
claims it, so give a native callback a path of its own.

Serve the generated `dist/.exact/auth/callback` at `/.exact/auth/callback`,
without a router fallback or trailing-slash redirect, and its script at
`/.exact/auth/callback.js`; with `host.web.authCallback`, the file at that path
and the script beside it with `.js` appended. `exact serve` and the render server
read the path from `routes.json` `authCallback`, which the build writes only for
a path of the app's own. Include the hidden `.exact/` directory in the upload.
With Wrangler or another static-assets uploader, verify that both URLs return
the generated files after deploying; if the uploader omits them, serve them
explicitly from the Worker. Keep the callback's `Cache-Control: no-store` and
`Referrer-Policy: no-referrer` headers.

### Native sign-in (`@exact/sign-in`)

The [sign-in recipe](recipes/sign-in.md) gives the call and server flow.

On iOS and macOS, an Apple-only request opens AuthenticationServices in the
calling session's window. The answer has an empty `id`, a `handle`,
`configURL`, `isAutoSelected: false`, Apple's `user` and authorized scopes
under `apple`, and `token.authorization` containing `id_token`, `code` and
`state`. First-authorization name and email, when supplied, are in
`token.user`. A dismissal returns `NetworkError`, as the web does; runtime
cancellation returns `AbortError`.
Backgrounding returns `NotAllowedError` for an open or waiting sheet.

Pass the raw server nonce in `params.nonce`. Both the native request and
the web authorization URL carry it unchanged. Apple's
[nonce property](https://developer.apple.com/documentation/authenticationservices/asauthorizationopenidrequest/nonce)
and [ID-token claims](https://developer.apple.com/documentation/signinwithapplejs/authorizationi/id_token)
describe checking the supplied value in the token. Exact does not hash it
on either host. Construction and fixture tests cover this rule; comparing
real Apple tokens from both hosts remains a device/provider qualification.

The `auth.apple` grant derives `com.apple.developer.applesignin`; there is
no separate app.json switch. Enable Sign in with Apple for the app's
Apple Developer App ID and use a provisioning profile that grants it.
The build signs the entitlement on a simulator or when the signing profile
allows it. On macOS, a build without the signed entitlement reports Apple
unavailable and requests return `NotSupportedError`. iOS leaves entitlement
validation to AuthenticationServices; an authorization failure returns `IdentityCredentialError` with Apple's code. A simulator run
does not establish successful sign-in on a signed device.

Pass both `publicKey` and passive `identity` to `get` for one system sheet
offering a passkey and Sign in with Apple. Passkeys owns the controller and
the call's lifetime; sign-in builds the Apple request and decodes its result
(LLP 1133.014 D10). Apple `withPublicKey` follows its entitlement availability.
A newer credential ceremony ends a pending passive request with `AbortError`.
Other credential sheets wait in session order, across passkeys and sign-in.
Active identity requests and `silent` or `conditional` mediation cannot share
the sheet. Google on Apple and `getCredentialState` remain unimplemented.
On Apple, use `@exact/oauth` through the system browser for Google.
On Android, Credential Manager offers Google both actively and passively
when Play services is enabled. A Google request runs alone.
See the [Android sign-in options](../packages/sign-in/README.md).

### Convex live queries

The `convex` recipe is the code for `@exact/convex`; this is what it leaves
out.

- **The deployment's address.** `convex(address, …)` takes its `CONVEX_URL`
  (`https:`) or the same origin as a socket's (`wss:`), so one build-time
  setting can name both it and the `net.websocket` grant.
- **`live.status`.** `connecting`, `open`, `ready` (results have arrived),
  `closed` (the socket ended or never opened: refresh `live`, as the recipe's
  `retry` does) or `failed` (Convex said something this client cannot follow;
  `live.error` says what, and a new connection would meet it again, so nothing
  retries it). A frame over the module's ceiling is one: the first frame of
  a connection carries every query's result, 8 MiB together unless
  `convex(url, functions, { maxMessageBytes })` says another.
- **A quiet socket.** Convex sends a frame every 15 seconds. The module asks
  its socket with `exactIdleTimeout`, so the host ends one that carries nothing
  for a minute (`convex(url, functions, { idleTimeoutMs })` says another), in
  real time, whatever the driver's clock. It ends as `closed`, which the
  recipe's `reconnect` opens again. So does a connection with no results by
  Convex's second ping, about half a minute after it opened, whatever
  `idleTimeoutMs` says: the module cannot tell opening frames that were lost
  from a first answer that late.
- **A query's lifetime.** Its identity is its function and arguments. One a
  screen no longer asks for is dropped at the second change after its last
  ask. One asked while the socket is closed, with nothing delivered for it,
  fails and is asked again when results arrive.
- **Values.** A Contract shape is closed (every field, no others) and holds no
  `bigint` or bytes: map a result with `cx.query`'s fourth argument. A value
  outside its shape fails that resource; the socket goes on.
- **Failures.** A failed query throws `ConvexFailure`: the resource fails and
  keeps what it showed (its `reason` is `""`, since Convex supplies no domain
  code, so `failure(x).code` is `"error"`). A mutation or an action rejects with one when Convex
  refuses it (`message` is Convex's, `data` a `ConvexError`'s payload), when
  the socket is not open (nothing was sent), and when the socket closes before
  the answer. That last one may have run, and the module sends nothing again
  on the next connection by itself. Refreshing `live` while its socket is
  open ends that socket's requests the same way: an unanswered mutation or
  action rejects with "a new connection replaced it" and may have run, and a
  mutation's failure carries `again`. When
  Convex refuses a token it closes the socket. A request sent behind the
  refused `setAuth` rejects with Convex's words, as `live.authError` has them:
  it did not run. When a token expires, Convex refuses it at whichever request
  meets it first, and one sent earlier (an action still running) may have run,
  so each rejects with "Convex refused the token before it answered (…); the
  mutation may have run".
- **Sending a mutation again.** The failure of a mutation whose connection
  ended before Convex answered carries `again`, a handle (none if you signed
  out after sending it). Once `live.status`
  is `ready` again, `cx.again(handle)` in a mutation's source sends the same
  request: Convex answers one it has seen with its first answer, so the write
  happens once, and runs one it never saw as the person signed in now. Keep
  the handle in state (`catch (e) { return { ok: false, again: e.again ?? -1 } }`)
  and offer the retry. A handle is good once (a mutation sent again and left
  unanswered again fails with the next), the module keeps the last hundred,
  and `cx.setAuth(undefined)` forgets them all, so a mutation is never sent
  again as the next person. An action has no handle: one that must not repeat
  carries its own key.
- **An action's reply** arrives as soon as Convex has it, and the queries may
  show what it wrote a moment later: a mutation's reply waits for them, an
  action's does not. A view that reads both can show them out of step.
- **A person's token.** `cx.setAuth(jwt)` in a mutation's source, with a JWT
  the deployment accepts (its `auth.config.ts`); `cx.setAuth(undefined)` signs
  out. In an `async` source it may follow an `await`; in a plain `.then`
  callback its send throws on the web. With `@exact/oauth`, signing in is one
  source: `async (_a, store) => { const r = await provider.signIn(store);
  cx.setAuth(provider.idToken(store) ?? undefined); return r; }`. When
  `live.authError` says the token expired, a source that awaits
  `provider.refresh(store)` and calls `setAuth` the same way renews it. The token stays in data code.
- **A source's synchronous part may not both send and `fetch`.** `setAuth`
  sends on the socket, and the runner refuses a mutation whose source does
  both before its first `await` (`a mutation cannot both send on a socket and
  fetch`): nothing is sent and its `then` does not run. Fetch first in an `async` source, await
  it, then call `setAuth`: `async () => { await fetch(signOutUrl, …);
  cx.setAuth(undefined); return … }`. If a call's frame never left anyway,
  the module still gives no answer for the wrong person and sends each
  mutation behind the token again, so Convex runs none as the person before;
  calling `setAuth` again sends it again.
- **An upload to a URL Convex signed** is one `async` source, since a
  mutation whose source sent may fetch after an `await`: `const url = await
  cx.mutation(api.files.uploadUrl, {}); await fetch(url, { method: 'PUT',
  exactBodyFrom: path }); return cx.mutation(api.files.saved, { … })` (a
  component's signed URL, such as R2's; Convex's own file storage takes a
  `POST`).
- **After a token change** no answer computed for another token is given,
  across a reconnect too, until Convex delivers it for the new one. The screen
  keeps what it showed until the new answers land: gate a signed-in screen on
  your own session, as with any backend. A refused token is `live.authError`;
  Convex closes the socket, and the next connection is signed out.
- **Renew a token before it expires.** Convex refuses an expired token only
  when a request or a query's rerun meets it, not on a quiet socket. Renew it
  from a Contract task (every 10 minutes for a token that lives an hour) with
  the same `refresh`-then-`setAuth` source.
- **Tests** run with no Convex. `server.ts` beside `app.ts` gives
  `@exact/convex/test/server.ts` the app's functions as plain JavaScript over
  memory, and `test` and `verify` start it (`apps/mosaic/server.ts`); its
  `app.json` needs `"server": { "database": false }`, since the stand-in keeps
  no database. A function's second argument is who asks, `{ identity }`: the
  `sub` of the JWT the client sent, unchecked, or `null` signed out. The
  stand-in takes the socket on any path that ends in `/sync`, and Convex's
  HTTP API answers too (`POST /api/mutation`, `/api/query`, `/api/action`,
  `Authorization: Bearer <jwt>`), so a test's `request` can write as another
  client; after both, `http: (request) => Response | undefined` answers the
  app's other routes (an auth endpoint), with CORS headers added. Keep the
  rules both run in a file with no Convex import (`convex/tiles.ts`). Each
  test starts an empty stand-in, including with `database: false`. Remote
  servers stay shared. Only `test` and `agent --test` share an ancestor's server,
  saying so; `verify` refuses an answering local server, including an ancestor's.
- **The socket origin of a test build.** `test` and `verify` start the
  stand-in at the socket origin the build reads, when that origin is a loopback
  address with a port (`ws://127.0.0.1:3210`). With a cloud origin, no stand-in
  starts and the tests run against that deployment. A setting
  (`"env": ["CONVEX_SOCKET_URL"]` in app.json, read as
  `import.meta.env.CONVEX_SOCKET_URL`) has the same value in a test or check
  build as in any build: the environment's, else `.env.local`'s, else `.env`'s,
  else the default in app.ts. Give tests, checks and drives the stand-in's
  origin in the environment:
  `CONVEX_SOCKET_URL=ws://127.0.0.1:3210 bun exact.mjs verify`.
- **Driving a native host against a real deployment.** The driver seeds a
  native host's randomness (`EXACT_AGENT_SEED`, 1 by default), so two launches
  draw the same session id and Convex answers the second's writes with the
  first's answers, without running them. Give each launch a new seed: `agent
  macos --seed 7 …`. The tests of one file launch at the file's seed too, on
  every host: give each test that writes its own `seed` line, first in the test.
- **Hosts.** The web, macOS, iOS, Android, Linux and Windows. A worker-placed
  source and any other host have no socket to send on. There, and for a read
  that need not be live, use Convex's HTTP client under `net.fetch`: `new
  ConvexHttpClient(CONVEX, { logger: false })` from `convex/browser` (`{ logger:
  false }` avoids its default logger drawing ambient `Math.random()`, which
  excludes the resource from launch bake and SSR caching), then
  `await http.query(api.messages.list, { channel })`.

#### Convex Auth

With Convex Auth (`@convex-dev/auth`) the deployment runs the OAuth flow, and
the client calls its mutations: one that starts a sign-in (`{ redirectTo }` to
`{ redirect, state }`), one that completes it (`{ code, state }` to tokens),
`refreshSession` (`{ refreshToken }` to tokens) and `signOut` (`{ refreshToken }`). Its React
hooks and browser session manager do not run in a data module. Call the
mutations with `cx.mutation`, open `redirect` with `openAuthSession` (it and
`authCallback` are declared for every app in `app.contract.d.ts`), keep the
refresh token with `store.set` under a `secret.keep` grant on native hosts, and
give the access token to `cx.setAuth`. This direct token flow exposes web tokens
to page scripts. For [web sessions](recipes/web-sessions.md), put the flow behind
your server's HttpOnly cookie; `cx.setAuth` does not turn a bearer token into a
cookie. The mutations' names are the deployment's:

```ts
const SESSION = 'example.session';
export const grants = [`net.websocket ${CONVEX}`, 'auth.session https://accounts.google.com', `secret.keep ${SESSION}`].join('\n');

// sources of `sources`
signIn: async (_a, store) => {
  const callback = authCallback(), mine = crypto.randomUUID();
  const started = await cx.mutation(api.auth.startSignInWithGoogle, { redirectTo: `${callback}?state=${mine}` });
  const back = new URL(await openAuthSession(started.redirect, { callback, state: mine })).searchParams;
  const failed = back.get('convexAuthError');
  if (failed !== null) return { ok: false, error: failed };
  const done = await cx.mutation(api.auth.completeSignInWithGoogle, { code: back.get('convexAuthCode') ?? '', state: started.state });
  if (done.status !== 'complete') return { ok: false, error: done.userError.error };
  store.set(SESSION, done.tokens.refreshToken);
  cx.setAuth(done.tokens.accessToken);
  return { ok: true, error: '' };
},
signOut: async (_a, store) => {
  const refreshToken = store.get(SESSION);
  store.forget(SESSION);
  cx.setAuth(undefined);
  if (refreshToken === null) return { ok: true, error: '' };
  try {
    await cx.mutation(api.auth.signOut, { refreshToken });
    return { ok: true, error: '' };
  } catch {
    return { ok: false, error: 'Signed out here; the server could not confirm it.' };
  }
},
```

- **The state goes in `redirectTo`.** `openAuthSession` completes only on a
  callback that carries the `state` it was given, and Convex Auth sends back
  only `convexAuthCode` or `convexAuthError`. It keeps `redirectTo`'s query, so
  a state drawn in data code and written there comes back.
- **The code is `convexAuthCode`,** not `code`: an empty code is
  `INVALID_CODE`.
- **Resuming and signing out.** `live` needs neither `keep` nor
  `transient`: the runner keeps no stream's answer without `keep`, so a
  launch starts at `connecting` and a task gated on `ready` waits for this
  launch's socket. An answer an earlier build kept for `live` can show at one
  launch, until the socket is asked for, and is then forgotten. Once
  `live.status` is `ready`, a source sends `refreshSession` with the kept
  token, keeps the new refresh token and calls `cx.setAuth`; a reply with no
  new tokens means the session ended, so it forgets the kept one
  (`store.forget`). Renew the same way when `live.authError` says the token
  expired. To sign out, read the kept refresh token before forgetting it,
  because the deployment's `signOut` mutation takes `{ refreshToken }`. End the
  local session first by forgetting the token (`store.forget(SESSION)`) and
  clearing the client's auth (`cx.setAuth(undefined)`), then ask the server to
  revoke the token you read. A failed revocation is reported and changes
  nothing locally, since the session here is already over.
- **A drive needs a fixed origin.** Convex Auth checks `redirectTo`'s origin
  against its allowed redirect origins, and the driver picks a new port each
  run: drive with `agent web --port 3000` (or `EXACT_PORT`) and allow
  `http://127.0.0.1:3000`.
- **Native callbacks.** Convex Auth takes only HTTP or HTTPS `redirectTo` URLs.
  Declare `auth.callback https://app.example/auth/return` and allow its origin
  in Convex. Use only an HTTPS callback for this flow: `authCallback()` prefers
  a declared custom scheme when one is present. Apple requires iOS 17.4 or
  macOS 14.4 and the callback host's `webcredentials` association (the signed
  application identifier for devices and macOS; add `SIMULATORX.<bundle id>`
  for iOS simulators). Android uses Auth Tab when Exact can target a supporting
  browser before launch (the default or sole available browser), otherwise the
  callback's verified App Link (a browser chooser included); HTTP loopback still
  answers 501. The [HTTPS callback setup](#https-callbacks) describes the
  signing identities and association files.

## Supabase

The `supabase` recipe wires the session and a table; this is the rest. It was
tried against a loopback stand-in for Supabase's APIs, not a live project.

### Supabase session

Copy `supabase.ts` whole, this section's code and the next one's. The origin and the publishable key are settings:
`"env": ["SUPABASE_URL", "SUPABASE_KEY"]` in app.json, their values in
`.env.local`. Each Auth call keeps its reply under the `secret.keep` name; a
change to the session holds that name's lease (`store.exclusive`, LLP 1146 D5),
which ends when its callback settles. On every host, a callback that fails after
its first write that changes the value, or after it starts a request with effects,
loses the secret; one that fails before either keeps it. An answer holds one lease
at a time: a second `store.exclusive` while its first waits or is held is refused
with "nested secret leases are unsupported".

```ts
import { PostgrestClient } from '@supabase/postgrest-js';
import { StorageClient } from '@supabase/storage-js';
import { FunctionsClient } from '@supabase/functions-js';
import type { Store } from './app.contract.d.ts';

// The project's URL and publishable key, settings in app.json's `env`: neither is a secret.
export const PROJECT = import.meta.env.SUPABASE_URL ?? 'http://127.0.0.1:54321';
const KEY = import.meta.env.SUPABASE_KEY ?? 'anon-key';
export const SESSION = 'supabase.session';

type Session = { project: string; access_token: string; refresh_token: string; expires_in: number; expires_at: number; user: { id: string; is_anonymous: boolean } };
export class AuthError extends Error {
  readonly reason: string; // what a failed resource or mutation shows as its code
  constructor(readonly status: number, readonly code: string, message: string) { super(message); this.reason = code; }
}
// Auth's answers to a refresh token it will never take again.
const ENDED = ['refresh_token_not_found', 'refresh_token_already_used', 'session_not_found', 'session_expired'];

// The session's changes, one at a time: a refresh, a sign-in and a sign-out each
// read what is kept inside the lease, so none writes over another's result. A
// lease whose work throws after a POST forgets the secret (LLP 1146 D5), so the
// work's error is carried out of the lease and thrown there.
async function exclusive<T>(store: Store, work: () => Promise<T>): Promise<T> {
  type Done = { value: T } | { error: unknown };
  const leased = store as Store & { exclusive(name: string, work: () => Promise<Done>): Promise<Done> };
  const done = await leased.exclusive(SESSION, () => work().then((value) => ({ value }), (error: unknown) => ({ error })));
  if ('error' in done) throw done.error;
  return done.value;
}
// A session kept for another project's URL is not this one's.
const kept = (store: Store): Session | null => {
  const s: Session | null = JSON.parse(store.get(SESSION) ?? 'null');
  return s?.project === PROJECT ? s : null;
};

// One Auth (GoTrue) call that answers a session, kept with its expiry on the app's clock.
async function auth(store: Store, now: number, path: string, body: object, jwt = KEY): Promise<Session> {
  const res = await fetch(`${PROJECT}/auth/v1/${path}`, { method: 'POST', body: JSON.stringify(body),
    headers: { apikey: KEY, Authorization: `Bearer ${jwt}`, 'Content-Type': 'application/json' } });
  const out = await res.json();
  if (!res.ok) throw new AuthError(res.status, typeof out.error_code === 'string' ? out.error_code : '', out.msg ?? out.message ?? `Auth answered ${res.status}`);
  if (typeof out.access_token !== 'string' || typeof out.refresh_token !== 'string' || typeof out.user?.id !== 'string' || !(out.expires_in > 0))
    throw new AuthError(res.status, 'bad_session', 'Auth answered no session');
  const s = { ...out, project: PROJECT, expires_at: Math.floor(now / 1000) + out.expires_in };
  store.set(SESSION, JSON.stringify(s));
  return s;
}

/** A new anonymous user, unless a session is kept. */
export const signInAnonymously = (store: Store, now: number) =>
  exclusive(store, async () => kept(store) ?? auth(store, now, 'signup', { data: {} }));

// Due for a refresh at `now` (`time.epochAtZero + performanceNow()`): a quarter of its life left, at most five
// minutes, so the minute tick reaches a five-minute token in time.
const due = (s: Session | null, now?: number): s is Session => s !== null && now !== undefined
  && s.expires_at * 1000 - now <= Math.min(300_000, s.expires_in * 250);
// The refreshed session, or `null` when Auth has ended it. A reply lost on the way is
// asked for again at once, inside Auth's reuse interval, which answers it as before.
async function refresh(store: Store, s: Session, now: number): Promise<Session | null> {
  const ask = () => auth(store, now, 'token?grant_type=refresh_token', { refresh_token: s.refresh_token });
  try {
    return await ask().catch((e: unknown) => { if (e instanceof AuthError) throw e; return ask(); });
  } catch (e) {
    if (!(e instanceof AuthError && ENDED.includes(e.code))) throw e;
    store.forget(SESSION);
    return null;
  }
}

/** The kept session, or `null` when signed out; given `now`, refreshed first when due. */
export async function session(store: Store, now?: number): Promise<Session | null> {
  if (!due(kept(store), now)) return kept(store);
  return exclusive(store, async () => {
    const s = kept(store);
    return due(s, now) ? refresh(store, s, now!) : s;
  });
}

/** Supabase's own clients, sending the session's access token; given `user`, only that user's. */
export async function supabase(store: Store, now?: number, user?: string) {
  const s = await session(store, now);
  if (s === null || (user !== undefined && s.user.id !== user)) throw new AuthError(401, 'signed_out', 'Signed out');
  const headers = { apikey: KEY, Authorization: `Bearer ${s.access_token}` };
  return {
    user: s.user, headers,
    db: new PostgrestClient(`${PROJECT}/rest/v1`, { headers }),
    storage: new StorageClient(`${PROJECT}/storage/v1`, headers),
    functions: new FunctionsClient(`${PROJECT}/functions/v1`, { headers }),
  };
}
```

### Supabase sign-out and Apple sign-in

The rest of `supabase.ts`:

```ts
/** Signs this device out. Revoking its refresh token is best effort: offline, the token stays valid on the server. */
export const signOut = (store: Store, now: number) => exclusive(store, async () => {
  let s = kept(store);
  if (due(s, now)) s = await refresh(store, s, now).catch(() => s);
  store.forget(SESSION);
  if (s !== null) await fetch(`${PROJECT}/auth/v1/logout?scope=local`, { method: 'POST',
    headers: { apikey: KEY, Authorization: `Bearer ${s.access_token}` } }).catch(() => undefined);
});

/** Sign in with Apple's ID token, linked to `user`, the anonymous user the sheet
 * opened for. An Apple ID that already has an account throws `identity_already_exists`
 * and keeps the anonymous session: switching leaves its data behind, so it is the
 * app's choice (`true`). */
export const signInWithApple = (store: Store, idToken: string, nonce: string, now: number, user: string, switching = false) =>
  exclusive(store, async () => {
    let s = kept(store);
    if (s?.user.id !== user) throw new AuthError(401, 'signed_out', 'Signed out');
    if (due(s, now)) s = await refresh(store, s, now);
    if (s === null) throw new AuthError(401, 'signed_out', 'Signed out');
    const body = { provider: 'apple', id_token: idToken, nonce };
    if (!s.user.is_anonymous || switching) return auth(store, now, 'token?grant_type=id_token', body);
    return auth(store, now, 'token?grant_type=id_token', { ...body, link_identity: true }, s.access_token);
  });

// Auth checks that an ID token's nonce is the hex SHA-256 of the nonce it is given: ask Apple for this.
export async function sha256(text: string) {
  const bytes = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text)));
  return [...bytes].map(b => b.toString(16).padStart(2, '0')).join('');
}
```

### Supabase accounts

- **The project:** enable anonymous sign-ins; give each table a `user_id uuid
  default auth.uid()` column and row-level security policies on it for the
  `authenticated` role (an anonymous user has it too), and the bucket policies
  on the first folder of an object's name, which is the user's id here. Row
  security that refuses a read answers an empty list, not an error.
- **Sign out** from a mutation that refreshes `session`, passing the press's
  time: `signOut: async ([now], store) => { await signOut(store, now); return {
  ok: true, error: '' }; }`. The recipe's `anonymous` task then signs in a new
  anonymous user. Until a read of the new user lands, and while a `when` is
  false, a resource shows its last answer: put the user in the answer and show
  rows only when it is `session.userId`, as [your own REST
  server](recipes/rest-backend.md) does with `owner`.
- **A refused refresh** (`refresh_token_not_found` and the other ended
  sessions) forgets the session, and `session` answers `null`; a 429, a 5xx or
  no network keeps it for the next tick, and a reply lost on the way is asked
  for again at once. Auth takes a refresh token again within its reuse interval (10 s
  by default), or when it is the active token's parent, and revokes the session
  for any other reuse ([Supabase
  sessions](https://supabase.com/docs/guides/auth/sessions)); the lease keeps
  two answers from spending one token. A session kept for another
  `SUPABASE_URL` is ignored, and its token never sent there.
- **Sign in with Apple** links the Apple ID to the anonymous user. The project
  enables manual linking, and its Apple provider lists the app's bundle ID.
  `@exact/sign-in` passes `params.nonce` to Apple unchanged, and Auth compares
  the token's nonce with the hex SHA-256 of the nonce it is given: before the
  press, draw `raw = crypto.randomUUID()` and ask Apple for `await sha256(raw)`,
  then call `signInWithApple(store, credential.token.authorization.id_token,
  raw, now, user)`, `user` being the `session.userId` the sheet opened for. That
  is the native credential. On the web the ID token stays with the app's server
  ([sign-in recipe](recipes/sign-in.md)), whose token's audience is the
  Services ID, which the Apple provider then lists too; that server makes the
  exchange, with the anonymous session to link, and hands back the session.
  An Apple ID with an account of its own throws `identity_already_exists`
  (`failure(x).code`, from `AuthError`'s `reason`) and keeps the anonymous
  user; switching (`signInWithApple(…, true)`) leaves that user's rows behind.
- **The tokens:** on the web `secret.keep` is the page's `localStorage`, where
  supabase-js keeps them in a browser, readable by any script on the origin;
  on Linux an unencrypted file. A web refresh token out of scripts' reach needs
  the exchange behind your server and an HttpOnly cookie ([web
  sessions](recipes/web-sessions.md)).

### Supabase Storage and Functions

From a test app's sources, after `const { db, storage, functions, user,
headers } = await supabase(store, now, owner)` and `images =
storage.from('images')`, `owner` being the `session.userId` the file was chosen
under, so a write queued across a sign-out is refused:

```ts
ok(await images.upload(`${user.id}/a.png`, new Uint8Array([137, 80, 78, 71]), { contentType: 'image/png', upsert: true }));
(ok(await storage.from('images').list(user.id)) ?? []).map(f => f.name)
ok(await images.remove([`${user.id}/a.png`]));
ok(await functions.invoke<{ greeting: string }>('hello', { body: { name: 'Ada' } }))?.greeting ?? ''
```

A native request holds at most 4 MiB, so a photo goes up from its file
(`fs.read` of its folder) with `fetch`, which streams it from disk:

```ts
const res = await fetch(`${PROJECT}/storage/v1/object/images/${user.id}/photo.jpg`, { method: 'POST', exactBodyFrom: 'app:/tmp/photo.jpg',
  headers: { ...headers, 'Content-Type': 'image/jpeg', 'x-upsert': 'true' } });
if (!res.ok) throw new Error((await res.json()).message);
```

### Supabase limits

- **`@supabase/auth-js`, and so `@supabase/supabase-js`.** The build refuses
  both for their uses of the DOM's and Node's globals: the Auth client reads
  `window`, `location`, `localStorage` and `navigator.locks` on browser-only
  paths, and Realtime's socket factory reads `process`. The umbrella client
  with `accessToken` would serve tables, Storage and Functions, at 403 KB of
  web JavaScript to these three packages' 92 KB.
- **Realtime.** The socket lasts longer than a single answer.

### Child processes (`@exact/child-process`)

A desktop app's data code starts a program with Node's names (LLP 1133.007). Each streaming child takes one of the app’s 16 child slots. Network streams have 16 slots of their own. Each streaming child and network stream also reserves its response ceiling against the independent lane’s byte budget. One-shot processes have 16 slots and a separate 64 MiB budget. A single one-shot can exceed that byte budget when it runs alone (LLP 1133.007 D3). A refused spawn starts no child. When room opens, refresh the resource to retry.
A resource answers `spawn(program, args, {exactStream})`: the child lives
while the resource holds it, and its mapper hears `spawn`, `stdout`,
`stderr`, `exit`, `close`, `drain`, `ready` and `ready-timeout`, with the
incarnation's handle (`write`, `end`, `kill`). An answer awaits `execFile`
for a one-shot run. Each program needs a grant line naming it
(`process.spawn path:ssh`, `process.spawn /usr/bin/tar`); a call with none is
`grant-missing`. Only a person's input or the app's own code starts or
drives a child: a tool's call, a wake or a device event is refused
`person-required`, and its commit lets no child go. Under the agent nothing
runs unless the drive names it: `--process <program>=script:<file.json>`
answers from a script on the agent's clock. macOS and Linux run it; every
other target answers `NotSupportedError`, which `processStatus()` says
ahead. The options, events and limits are `docs/reference.md`'s "Child
processes".

### Tools: what a call answers

A `tool` line offers a root action to callers outside the app: the agent
driver, and, through its face in `app.json` `intents.tools`, Siri and
Shortcuts (App Intents), Android's assistants
([AppFunctions](https://developer.android.com/ai/appfunctions)) and a
browser's agent ([WebMCP](https://webmachinelearning.github.io/webmcp/)). Every door
answers one envelope (LLP 1111 D4), and `state.intents.calls` keeps the
last twenty with their `door`:

- `outcome`: `ok`, `failed`, `superseded`, `timeout`, `interrupted` or
  `refused`. `certainty`: `none` (it did not run), `applied` (it ran and
  its work settled) or `uncertain` (it ran, and its effect may or may not
  have landed: read before calling again).
- `reason`, one word where there is one: `unavailable` (not offered on that
  door, `available when` false, a face that changed), `arguments`, `busy`
  (5 s behind another call or a wake, what it reports still being answered,
  storage still writing), `cancelled`, `refused-commit`, `background`,
  `person-required`.
- `value` is what `returns` reads (null when refused), and `message` a
  sentence for the caller. The record adds `cancelled`.

A refresh does not make a call `busy`: `returns` and `fails when` read a
resource's standing value (its last answer, its placeholder, a family's
gathered list), and `pending`, `failed`, `failure` and `current` answer at
once.

**A cancelled call.** A browser's agent aborting `execute`, or the system
cancelling an intent's task, cancels the call (the door sends
`{"op":"cancel","id":<call>}`). One still waiting never runs: `refused`,
`none`, `cancelled`. One already dispatched runs to its end, since its
commit has landed and what it started is the app's to finish; its record
says `cancelled: true`, and the journal that the caller left.

**A face's doors.** `doors` defaults to `apple`, `android` and `web`; a `destroys` tool's is `apple` alone. `mcp` (MCP clients
on the same Mac) is never a default, and a `destroys` tool may name it. A face
that names `apple`, `android` or `web` takes and returns only strings, numbers,
bools and enums, else `intents-face-type`; a face that names only `mcp` keeps the
plan's types. No host serves the `mcp` door yet.

**On Apple**, a faced tool whose `returns` is `string` speaks the returned
string (`ProvidesDialog`) and passes it as the action's output
(`ReturnsValue<String>`). When `fails when` fires, the door speaks the tool's
non-empty returned string instead of the generic uncertainty message. A
parameter's `prompt` sets Siri's `requestValueDialog`, `apple.systemImage` sets
the App Shortcut's SF Symbol (default `"app"`), and `apple.openOnFailure: true`
conforms the intent to `ForegroundContinuableIntent` so a `fails when` failure
offers to open the app.

**On the web**, each faced tool is registered with `document.modelContext`:

- `readOnlyHint` for a `reads` tool whose reach (its action, the actions
  it calls, the `then`s of what it sends) has no `send`; `consequentialHint`
  for `destroys` and for every `writes` except `writes additive closed`,
  which only adds to the app's own data; `untrustedContentHint` when
  `returns` is a string, whose text may not be the author's (a note, a
  review).
- `outputSchema` is the envelope, its `value` typed from `returns`, and
  `execute` resolves with it for every outcome. It never rejects: an agent
  learns nothing of a rejection but "OperationError".
- A face parameter's `title` and `description` are its input schema's
  (`"page": { "title": "Page", "description": "The page you have read up
  to.", "type": "integer" }`); App Intents shows the same two words.
- A face that reaches `web` needs a `tool` line whose description is not
  blank (`intents-web-description`) and whose name is at most 128 characters
  (`intents-web-name`), as WebMCP requires; shorten or fill the `tool` line,
  or leave `web` out of the face's `doors`.
- A route with no `activate=` that would wait for the reader is `idle` in
  an app with a faced tool on the web door, so the agent finds the tools
  once the page has loaded. A declared `activate` is kept.
- From Chrome 160 an agent may read a page's tools before `load`, so a
  page that does not wait for interaction (`idle` included) asks it to wait
  for them with `document.modelContext.waitForToolsUntil`: from its head,
  until the runtime's first registrations settle, its load fails, or 10 s
  pass. Each later registration, such as a tool offered again once its
  `available when` is true, asks the agent to wait too. An
  `activate=interaction` page asks nothing: it registers no tool before
  the person acts.
- `document.modelContext` exists only in a secure context: on `https`, on
  `localhost` and on `127.0.0.1`, not on a LAN address over `http`
  (Chrome 157 with `--enable-features=WebMCP`: none at
  `http://192.0.2.4:<port>`). To try a LAN host, serve it over HTTPS or
  start Chrome with `--unsafely-treat-insecure-origin-as-secure=<origin>`.
- The web build writes each web-door tool's registration as a literal
  `registerTool({ name, title, description, inputSchema, outputSchema,
  annotations, execute }, { signal })` call on `document.modelContext`, in
  its own `webmcp-<hash>.js` script. Every page except a rendered
  `activate=interaction` page links it via `<link rel="modulepreload">`, so
  a scanner that reads the page's scripts without running them finds every
  tool's schemas and annotations there.

**On Android 16 and later**, the APK's generated `AppFunctionService`
offers one function per tool whose face names `android`. An assistant
with permission to call app functions uses `exact.app.ExactAppFunctions#<tool>`.

- The assistant sees the face's title and the tool's description, plus each
  parameter's title and description. An integer parameter uses `Long` and
  other numbers use `Double`.
- For an entity, supply an id or title. An exact id wins. Otherwise the text
  must occur in the title or description of exactly one indexed entry of
  that kind (`@exact/search-index`), ignoring case and accents. The tool
  receives its id. An ambiguous argument returns up to five matching titles.
- A call uses the running session or starts one without a window. Cancelling
  its coroutine cancels the call. The function is disabled while the tool's
  `available when` is false.
- `ok` returns the value. An `AppFunctionException` carries the message for
  other outcomes. The reasons `arguments`, `unavailable`, `busy` and
  `cancelled` map to invalid argument, disabled, limit exceeded and cancelled
  respectively. Other failures use the app's unknown error. A tool that
  fails through `fails when` can return a nonblank string as the message.

An app may also declare its own `AppIntent` in `modules/apple/*.swift` or a module's
`apple/launch/*.swift`. Apple builds extract those modules' constants and combine their
metadata with generated faces in the app's `Metadata.appintents`, even with no faced tools.
An app with native intents links its module library at launch so the system can resolve the
intent before any view opens. Launch-part extraction uses the target's compilation conditions,
including `DEBUG` for its debug configuration. On Linux, authored `openAppWhenRun`, `isDiscoverable`,
introduced iOS/macOS availability and scalar parameter defaults are preserved; defaults that
cannot be represented exactly and unsupported declarations fail the build.
Linux builds also refuse more than one App Shortcuts provider across modules and generated faces.
A launch part can import ExactToolDoor, which a plan with a tool links, and call the public `ExactTools.call` door (LLP 1133.023 D15).
Each module in `app.json` `launch` needs a part for every host the app declares or the build
selects: `apple/launch/*.swift`, `web/service.js`, `linux/launch.rs` or `android/launch.rs`.
Windows takes no launch part, so an app with `launch` modules does not build for Windows.
The build refuses a missing part and names the module and the host. Android runs the `launch`
list once, before the host boots.
The `--extensions` selection applies to native and generated intents alike.
On Linux, native `IntentFile` content types may use `UTType(importedAs:)` or the constants
`.image`, `.png`, `.jpeg`, `.heic`, `.heif` and `.data`.

### File parameters on an Apple face

On a string parameter, declare `"type": "file", "accept": ["image/png", "image/jpeg", "image/heic"]`
and set the face's `"doors": ["apple"]`. Accepted MIME types come from `scripts/document-utis.json`,
excluding directories. Set `host.ios.minimumOS` to `"18.0"` or later and `host.macos.minimumOS`
to `"15.0"` or later: App Intents' `IntentFile` initializer with `supportedContentTypes` needs them.

The accepted MIME types map to UTI identifiers in `scripts/document-utis.json`. A type the
supported Apple platforms do not declare (Markdown and Ogg audio) is refused at build time.
The generated action copies the file before calling the tool; only the path crosses the door.

The tool receives an `app:/tmp/picked/…` path, as a file input does. Each file is at most 64 MiB;
the copy lasts until the next process launch, including after the caller cancels. Read it under
`fs.read app:/tmp/picked`, or copy it to durable app storage before returning if it must survive.
WebMCP and AppFunctions take their arguments as values, with no file handoff;
a file face naming either is refused at build time. The call's existing time bounds stay the same.

### Global shortcuts

Import `globalShortcut`, `globalshortcut`, and `globalshortcutup` from
`@exact/global-shortcuts` and declare the `device.global-shortcuts` grant.
Keep the registration resource in the view. Bind the root’s press and
release handlers to separate actions. Each receives the shortcut ID and
can take a second argument of type `GlobalShortcutEvent` with `id` and
`keys`. Check `globalShortcutStatus().releaseEvents` for hold actions.
macOS delivers both events. Windows supports presses only. Linux currently
has no global shortcut registration.

On macOS a session whose window is hidden while another app has focus is still
in the foreground, so a shortcut press can call `getUserMedia(audio=true)` from
`@exact/media-capture` and pass the audio track to `@exact/speech-recognition`.
A background wake cannot start either. A drive's `prefer visibility-state hidden` stands
for the app leaving the foreground, refusing starts and aborting active
recognition; to test this flow, hide the window itself. The
[hold-to-dictate steps](../packages/global-shortcuts/README.md#hold-to-dictate-on-macos)
cover the permissions, the track, the release and cleanup.

On Windows a held chord fires once per press. `windows.repeat=true` on the resource
(`globalShortcut(id="fade", keys="Control+Alt+F", windows.repeat=true)`) asks for a press
for each keyboard repeat. The host keeps one registration for each chord,
so while any registration resource for a chord asks for repeat, every resource for that chord
hears each repeat.

On macOS, `keys="MetaRight"` binds Right ⌘ and `keys="AltRight"` binds
Right ⌥. Each fires on press and release. The monitor sees only modifier
changes, so Right ⌘ fires as part of ⌘C and Right ⌥ fires when someone types
a character with it. Windows returns `reason="unsupported"` for both codes.
Hosts without global shortcuts report `NotSupportedError` for the operation.

Like modifier pairs, these triggers require the Accessibility grant. A missing
grant gives `reason="not-allowed"`. For a modifier trigger, `registered: true`
means the permission gate passed and the system accepted the monitor. It is
not proof of delivery. Modifier triggers depend on the system delivering
modifier-flag changes to a global monitor, as measured on macOS 27.2.

To observe listen-only pointer button presses and releases delivered to other
apps on macOS and Windows (LLP 1133.025 D3a), import `globalPointer`,
`globalpointerdown`, `globalpointerup`, `GlobalPointer`, and
`GlobalPointerEvent` from `@exact/global-shortcuts`, declare
`device.global-pointer`, and gate the live resource on recording state
(`resource pointer = globalPointer() when recording as shape GlobalPointer`).
A press in the app's shown window or a registered `globalShortcut` press can
open the reader (including while hidden); launch, tools, timers, wakes,
background actions, and data code are refused `NotAllowedError`
(`person-required`). Leaving the last reader or resetting the runtime ends the
OS monitor/hook and drops unheard edges. Each delivered edge carries `"pointer"`
input evidence for 5,000 ms. Moves, wheel events, keys, and in-app input are
excluded, and unsupported targets refuse the read with `NotSupportedError` (web
builds refuse listed input rows with `web-listed-input`).

## Views, layout, and interaction

For an attachment of any type, use `input type="file"` with no `accept` (or
`accept="*/*"`) and `multiple` when needed. `showPicker("attach")` opens the
input with `id="attach"`; `change` receives `Picked[]` with copies under
`app:/tmp/picked/`. A copy's file name is not the file's: `path` is
`app:/tmp/picked/<id>.<ext>`, `<id>` from the launch and a counter, and `name` is the
original name. Read the bytes at `path` (grant `fs.read app:/tmp/picked`), and show or
upload them under `name`. A specific `accept` list remains bounded to image/video
types and the app's `file_handlers`. For audio, declare `audio/mpeg`, `audio/wav`,
`audio/mp4` or `audio/ogg` in `file_handlers` and name those exact types in `accept`;
`audio/*` remains outside the admitted wildcard types. XHTML uses
`application/xhtml+xml` in the same way. On Linux the agent can answer a held
picker, but the live picker is unavailable (LLP 1069.002, "Any-type input").
Android uses the system Photo Picker for `image/*`, `video/*`, or both wildcards,
when the picker is available. Specific MIME types and other lists
use the document picker; unknown extensions leave its filter unrestricted, with
`accept` checked after import. Both support `multiple` and return copies; no
photo-library or storage permission prompt is needed. Back fires `cancel`.
HEIC/HEIF stays original for an empty `accept`, `*/*`, `image/*` or an explicit
HEIC/HEIF type or extension. A specific list containing `image/jpeg`, `.jpg` or
`.jpeg` also offers HEIC/HEIF in the document picker, then converts it to upright
JPEG at quality 0.9 without location metadata. The delivered type
must still match `accept`; conversion failures fire `cancel` with a journal reason.

The view forms are element, component use, `if`/`else` (and `else if`),
keyed `for`, exhaustive option `match`, and `children`. Wrap root regions in a
stable element.
A literal `role` must name a concrete ARIA role, or it is refused.
`aria-activedescendant` names the active option while a field keeps focus
([combobox recipe](recipes/combobox.md)); the web exposes it, and other hosts carry it
without using it.
An empty string (`""`) — literal or bound — on a string-valued `aria-*`
attribute (including `aria-controls`, `aria-labelledby`, `aria-label`,
`aria-orientation`, `aria-activedescendant`, `aria-current`, `aria-keyshortcuts`, and
`aria-valuenow`) or on a field hint (`spellcheck`, `autocapitalize`, `autocorrect`,
`enterkeyhint`, `inputmode`) omits or clears the property on every host rather than writing it
empty. Kept as written: an explicitly decorative image's `alt=""` (and `aria-label=""` on
`image`), string-bound `aria-invalid`, and integer `aria-*` attributes (`aria-level`,
`aria-posinset`, `aria-setsize`, `aria-rowcount`, `aria-rowindex`). The ten boolean
ARIA attributes (`aria-selected`, `aria-expanded`, `aria-disabled`, `aria-busy`,
`aria-hidden`, `aria-modal`, `aria-required`, `aria-atomic`, `aria-multiselectable`,
`aria-readonly`) and the five word-valued ARIA attributes that accept a bool
(`aria-checked`, `aria-pressed`, `aria-invalid`, `aria-haspopup`, `aria-current`) also
accept `option<bool>`: `none` omits or removes the attribute on every host (e.g.
`aria-expanded=(hasChildren ? some(open) : none)` on a tree leaf), and `some(true)` /
`some(false)` writes the state. `aria-multiselectable` needs a literal `role` of `listbox`,
`tree`, `grid`, `treegrid` or `tablist`. `aria-readonly` needs a literal `role` that
takes it (such as `grid`, `listbox`, `slider` or `textbox`), or a `select` or `th`
without a `role`; `input` and `textarea` refuse it and take HTML's `readonly`.
`aria-checked` also takes `"mixed"`; a literal `"mixed"` is refused on `radio`,
`menuitemradio` and `switch`, including `input type="radio"` and a `switch`
checkbox. A checkbox `input`'s state is its `checked` on every host, whatever its
`aria-checked` says, as a browser exposes it.

Content pages can use `p`, `strong`, `em`, `blockquote`, `ul`, `ol` and `li`.
The web emits the corresponding HTML elements in the built page and when the
app updates it. A paragraph holds a string or text runs. Lists hold `li`
elements, including items from a keyed `for`. Write `li "First"` for a simple
item, or nest paragraphs and another list inside it. A `ul` draws a bullet
outside each item and an `ol` its number; `list-style-type` on the list or an
item chooses the marker (`none`, `disc`, `circle`, `square`, `decimal`). A
terminal draws the marker in the cells before the item, one cell apart. Use
`list` for a scrolling app list. Tables and description lists also emit their
HTML elements.

Contract spells a few HTML names differently. Write `view` for a plain
`div`, or `column` and `row` for flex layout. A plain `text` becomes a
`div` on the web and a `span` inside another text. Write `h1` through `h6`
for headings, `image` for `img`, and `link` for `a`. Give a field an
`aria-label`, or use `aria-labelledby` with the ID of its visible label.
Set the document title and description with `head title=… description=…`.
A field's Enter runs its `submit` action. For a disclosure, keep `open` in
state, show the body `if open`, and toggle it from a button.
A view chooses with `if`, as an action does; a count is
`xs.length`, never `count`, `len` or `.size`; a resource's placeholder is `else
empty()` (`[]` for a list), never `else []`. A component
call uses parentheses; a built-in element uses space-separated attributes.
`button "Save" press=save` is text-child sugar; an explicit text child is useful
when that label needs its own styling or driver id. A `button` is the web's
`<button>`: a block whose content is centred in its height and whose text is
centred (`text-align: center`). Give a sized button no alignment rows; write
`display="flex"` (a row) for an icon and a label side by side, and
`text-align="start"` on a list row or card made of a button.

Use the CSS and HTML vocabulary. Defaults matter: a bare box is block and
content-box, while `row` and `column` supply flex styles. Avoid unsupported
property names, invented CSS aliases, or unknown HTML tags. Read the schema and
tag mapping for admitted properties and units. CSS standard behavior does not
imply that every browser API is implemented on every host.

For a control that should remain a Tab stop but be announced as unavailable,
write `aria-disabled=true`. It does not stop `press`; check the unavailable
state in the action. Descendant controls and inline links inherit this
accessibility state unless they explicitly say `aria-disabled=false`. HTML
`disabled=true` removes a form control from focus.
Projected Apple segments, UIKit bar items and titles, and AppKit menu items keep
that accessibility state on the native item people encounter. UIKit menu rows
and alert actions stay selectable but read as enabled; UIKit's public disabled
states would stop their input.

`class=Style` applies literal style values; node attributes win. Conditional
classes choose among named styles (or `none`) with nested ternaries such as
`class=(c1 ? A : c2 ? B : none)` (up to 16 style arms; constant conditions fold
statically). Computed values go on nodes. Styles can also carry
`backgroundMaterial`, `glassGroup` and `buttonStyle`. In a conditional class,
each prop must be set in all arms or none, unless the node supplies its own
value. `backgroundMaterial="none"`
explicitly removes a material. There is no selector cascade, dynamic style
object, or arbitrary class-string composition. A style branch can mix a number
and a CSS keyword in a property's admitted value space; this does not add
general union types.
On a number-only row such as `opacity`, a computed branch known to be a string
is refused at build time even when another branch is numeric.

`image-rendering` controls a raster image's sampling and inherits through its
ancestors. `auto` smooths; `crisp-edges` uses nearest-neighbour sampling when
shrinking or enlarging; `pixelated` enlarges to the nearest integer multiple
with nearest-neighbour sampling, then smooths to the requested size. At a
fractional scale, `pixelated` and `crisp-edges` can differ. Use
`image "assets/sprite.png" width=96 height=96 image-rendering="pixelated"`
for enlarged pixel art. The value may be bound to state or supplied by a named
style. It changes paint, not the image's natural size or layout.
Native hosts preserve the source samples when the decode fits their image
budget; a larger image uses a smaller decode so it can still be displayed.

`background-image` takes up to four linear, radial, conic or repeating linear
gradients; `mask-image` takes one. Stops take percentages, or px lengths for
linear/radial gradients (unitless zero is allowed). A `radial-gradient()` takes
CSS's explicit radii before `at <position>`, with or without the shape keyword:
one px length for a circle, two px or % lengths for an ellipse. A size CSS does
not allow is refused. A gradient with px stops, for example:
`background-image="repeating-linear-gradient(-45deg, transparent 0 4.243px, #e6e6e6 4.243px 5.657px)"`.
A repeating gradient’s px period stays fixed as a box resizes; mixed px/%
and omitted stops use CSS fix-up after layout. A zero period paints its last
stop, as Chrome does. `background-attachment="local"` is still
refused: separate row backgrounds restart at each row, and repetition alone
does not make a virtualized list’s background follow its content.
`contract vocab background-image` gives the grammar and limits. AppKit’s, UIKit’s,
Linux’s and the web’s hatches match Chrome
([closed issue](../issues/closed/20261011-repeating-hatch-across-list-rows.md)). On UIKit
a repeating background with `background-attachment="fixed"` draws unfixed, as
any drawn gradient does there.

For scrolling, provide a bound and inspect measured layout. For virtualized
lists, use `list virtualized=true` (no other tag takes it), one direct keyed
`for`, and one flow root per row. On the web, give each row of a
`role="listbox"` list `role="option"`, on the row itself or on the element named
by its `swipeContent`. The option reports its position and the size of the full
list while mounted; native HTML item roles (such as a radio in a `radiogroup`)
and plain buttons in a menu report the same values. Under a non-list role, an
element authored with `role="none"` or `role="presentation"` receives no
generated position. A vertical list with `appearance="none"`
may also hold fixed content before and after that `for`; a second direct `for`
needs an element around it (all its rows mount). Fixed content cannot hold a
virtualized list. Fixed roots require nonnegative margin lengths, including percentages and
font-relative units, and static or relative positioning without vertical offsets
(`lower-collection-fixed-flow`).
Fixed content keeps its authored sibling layout and stays mounted even when the `for` is empty. It has no data-row key, cell styling,
`keep-mounted` entry or place in `aria-setsize`; give it an `id` for element
`scrollIntoView(id)`. Authored padding stays before the lead and after the trail.
A `for` inside a fixed element is eager and still receives
the development `long-list` notice at 200 rows.
Every row an eager `for` builds keeps its views and their decoded pictures, and
a picture off screen gives up its share of the image budget only when one on
screen needs it. So put a photo library (`@exact/photos`'s `photoAssets`) or any
grid of hundreds of pictures in rows of N in a virtualized list, as the
[long lists](recipes/long-lists.md) recipe does, and ask for the page after the
answer's `cursor` at `reachend`.
The list's `reachstart` and `reachend` fire when its content edges (the lead's
start and the trail's end, when present) come within `reach-margin` of the port
(one port by default),
and further ahead while a fling travels toward it; page from them rather than from
`scroll` (`docs/reference.md`, "Intersection visibility"). Its `visiblerangechange`
reports `(start: number, end: number)`, the half-open 0-based row range intersecting
the visible viewport (`rows.slice(start, end)`, or `(0, 0)` when empty or no row
intersects), excluding overscan, `keep-mounted` rows and fixed lead/trail content;
it fires once when the list first has a port and thereafter only when `(start, end)`
changes, so scrolling inside one row fires nothing. A `scroll-start="end"` list
fires no `reachstart` while it is still opening at its end; a short list whose settled
height leaves its first row within `reach-margin` of the port fires it once, after the
opening settles. A page of rows that lands at the start (new rows before the old first row,
or after a first row that stays first, such as a loading notice) re-arms `reachstart` even
while the list sits at offset 0, so the next page loads without the reader first scrolling
away from the start. A page that arrives at the end, a reorder, a replaced first row, or an
identical or empty answer does not re-arm `reachstart`. A vertical list needs `height`, `max-height`
or a growing `flex`, which may be computed (`max-height=(narrow ? "320px" : "640px")`).
A percentage bounds it only against a definite containing-block height (a plain
`column` is content-sized), and the bake refuses (`bake-scroll-unbounded`) only a
list with no bound at all, in its first 390×844 frame, so look at the list in each
layout it takes. It takes `estimated-item-height`. A horizontal one needs a
literal `display="flex"` and a positive `height` in points, literal or computed
(`height=(cardW / 0.68)`), takes `estimated-item-width` and CSS's `gap` (or
`column-gap`) between its cards, a nonnegative number, literal or computed, and
refuses wrapping, reversed or right-to-left flow, `justify-content` other than
`flex-start`, `align-content` other than `normal`, and `reorderdrop`. A vertical
list is a block, where CSS lays out no gap. Space its rows with `margin-bottom`
on the row root. Each side authored with `margin`, `margin-top` or `margin-bottom`
takes a fixed nonnegative length that is the same for every row, such as a
number of points, `"1px"`, `"0.5px"`, `"-exact-hairline"` (one device pixel), or
a length token with a fixed value across app modes on each host. A terminal row
can use fixed cell lengths (`"1lh"`, `"2ch"`) and base scale tokens
(`"space.lg"`). Include the row's main-axis margins in `estimated-item-height`
or `estimated-item-width`.
A vertical list refuses `justify-content`. Use `align-content="end"`
(or `"flex-end"`, the only non-start values accepted) to safely bottom-align a
short vertical list while keeping overflow at positive scroll offsets. An estimate may be
computed (`estimated-item-width=cardW`): when it changes, unmeasured rows take
the new estimate while mounted, measured and recalled rows keep their sizes and
the rows on screen stay where they are; a changed gap moves every card by it.
Main-axis padding (`padding-top`/`-bottom`, a row list's `-left`/`-right`) is
CSS's room before the first row and after the last, inside the scroll content:
room under a header laid over the list, or over a tab bar
(`padding-bottom="calc(env(safe-area-inset-bottom) + 49px)"`). It takes a
number, an `env()` length or its `calc()`, or a computed number, not a
percentage; the end that `reachend`, `scrollFollowEnd` and `scroll-start="end"`
reach is past it, and on iOS the pull-to-refresh spinner draws below
`padding-top` (a padding-bottom taller than the port has limits: LLP 1010
§6.9). `scroll-padding` (`-top`/`-bottom`, a row list's `-left`/`-right`, the
same forms) is where its `scrollIntoView` aligns a row, as CSS's snapport:
with `scroll-padding-top` equal to a header's height, the first row's
`block="start"` is `scrollTop` 0. Any scroll container takes it, not only a
virtualized list.

On Android a list that hears `refresh` pulls as Material 3's `PullToRefreshBox` does: a
downward drag at the top draws a 40 dp disc over the list at half the finger's travel,
without moving the list, and `refresh` runs when the finger lets go with the disc past its
80 dp threshold, a 160 dp pull (iOS sends it during the pull). The disc turns while
`refreshing` is true and goes up when `refreshing` turns false, or 350 ms after the release if the app never sets `refreshing`. A list that is already
refreshing stretches instead, and an empty list or one shorter than its box still pulls.

A scroller's `border-radius` clips its content on iOS and macOS as it does on the
web: at the padding edge, whose corners are the box's less the borders beside them.
The painted hosts (Linux, Windows, Android) clip the same way, so a child never
covers the border. On them a picture or a 2D canvas's bitmap in a rounded box also ends
at its content edge's curve, inside the border and padding.
A translucent border shows the box's background under it and none of the content,
and the scroll indicators stay inside the border. No wrapper with `overflow="hidden"`
is needed.
A scroller whose content flows from the end of its axis (`column-reverse`,
`row-reverse`) opens at `scrollTop` 0 at that end, and its overflow is reached at
negative offsets, as in CSS, on iOS, macOS, Android and the painted hosts.
For snapping (LLP 1008 §9), put `scroll-snap-type` on the scroller: `"x
mandatory"`, `"y mandatory"` or `"both mandatory"`, or the axis alone (`"x"`,
which is CSS's `x proximity`: it snaps only near an area). Put
`scroll-snap-align` on its areas: `"start"`, `"center"` or `"end"`, or two
values, the block axis's (y) then the inline axis's (x), as `"none center"`.
`scroll-snap-stop="always"` on an area keeps a scroll from passing over it, so a
fling moves one card or one page. `scroll-padding` insets the snapport and
`scroll-margin` grows an area. The web executes CSS. The native hosts share one
rule: the area position nearest where the platform would rest the scroll; for a
flick (a release faster than 50 points a second, or a mouse wheel's notch) at
least the next position its way from where the drag began, so a short quick
flick moves one card; short of the first `always` position past where it was
released; and for proximity only within a third of the snapport. iOS applies it
to UIKit's projected rest when a drag ends; macOS eases there when a trackpad
lifts (from where its momentum would carry the scroll) or once a mouse wheel
stops, on a scroller that has its `scroll-snap-type` when it first shows (one
that gains it later, or a reused list row that lacked it, glides as AppKit
flings it); Android aims its fling there. On Linux and Windows, a mouse wheel's
tick of 40 points or more moves one position at once, and its shorter ticks
scroll freely and, once the wheel stops, glide to rest as a flick in their
direction. Touchpad ticks on Windows (fractional `WM_MOUSEWHEEL` ticks without
a matching `RIM_TYPEMOUSE` wheel report, plus whole-notch frames inside that
run) and on Linux Wayland (`wl_pointer.axis_source` `finger` or `continuous`)
scroll freely and glide to the snap position nearest where they stopped (for
proximity, only within a third of the snapport), as Chromium rests a touchpad's
gesture.
On iOS, areas whose snap
positions (alignment and `scroll-margin` applied) are each multiple of the
scrollport, every one `scroll-snap-stop="always"` with nothing insetting the
snapport, page as UIKit's `isPagingEnabled` (SwiftUI's `.paging`) does. An oversized area stays freely scrollable while it covers the snapport.
Nested scroll containers own their descendants' snap areas: `hidden` is a
boundary; `clip` is not. When a commit moves the area a mandatory scroller rests
on, the scroller follows it (iOS, macOS, Linux and Windows; on Android the
reader keeps its offset). A commit that turns a scroller's `scroll-snap-type`
mandatory snaps it: with the area it rested on if that area moved, otherwise to
the nearest position (iOS, macOS, Linux and Windows). On iOS, tvOS and macOS a
written `scrollLeft` or `scrollTop`, or a non-zero `scrollBy(id, x, y)`, snaps
along each axis `scroll-snap-type` names, as CSS Scroll Snap snaps a
programmatic scroll (for proximity, only within a third of the snapport), and
passes over `scroll-snap-stop="always"` areas. A virtualized list also reads at
most 64 unmounted row roots near the projection (iOS, macOS; on Android around
its offset when a touch lands and around the projection at the release), from
their measured or estimated sizes, and an unmounted `always` row between the
release and the rest holds it; descendants and layout-dependent displacement
need mounted rows.

To let a person pinch to zoom a photo, a diagram or a board, put it alone in a
`scroll` and write `-exact-max-zoom` (and `-exact-min-zoom` below 1 to zoom a
large child out; each defaults to 1) on the scroll: `scroll
-exact-max-zoom=4` holding one `image width="100%" height="100%"
object-fit="contain"` is a photo viewer (LLP 1057.001.000). The child keeps its
layout and is drawn scaled; the scroll's extent grows with it and centres it
while it is smaller than the port, so do not align it (`align-items`,
`justify-content`, an `auto` margin and the like are `lower-zoom-align`). The
pinch, the bounce at the limits and the double tap are the platform's;
`touch-action="manipulation"` turns the double tap off, and on a double-tap path
a `press` on content that is not a control waits for the second tap. `scrollZoom`
is the zoom as `scrollTop` is the offset: write it for Fit and 2× buttons (with
`scroll-behavior="smooth"` it animates), and read it as `e.scrollZoom` on the
`scroll` event's `ScrollEvent`; mirroring every `scroll` into the state you
bind is safe. Linux has no touch pinch or double tap, and a pinch on Windows
has no bounce: `contract vocab -exact-max-zoom` says what each host lacks.

A vertical `list virtualized=true` takes `reorderdrop`. A grouped settings list
(`appearance="auto"` or `listStyle="inset-grouped"`) also takes it when all
its rows are mounted. Key the rows by strings: the action receives their keys
as strings, and the compiler refuses a reorder row's `for` keyed by another
type. Each handle names the list with `reorderFor`. A settings row moves within
its own section. Its action gets the next keyed row in that section, or `none`
at the end. Both event IDs name the settings list.
Virtualized lists that share a `reorderGroup` (each with a `reorderdrop` and an
`id`) exchange rows. A grouped list builds every row and reorders only within
itself, so the build refuses a `reorderGroup` on it. Remove `reorderGroup`, or
write `list appearance="none" virtualized=true` without `listStyle`, with its
sections flattened into one keyed `for` directly in the list. The drop fires once on the list the row lands in, with
the dragged row's key, then the key it lands before (`none` at the end) and,
for an action taking one more parameter, `ReorderEvent { from, to }`.
The action decides where the row goes: a board whose cards join the bottom
of the column they are dropped on ignores that key when `from != to`. A board
has columns in a horizontal `scroll`, each with a header, a grouped list and
a quick-add. Give the list `flex=1 min-height=…` so its scroll box fills the
available height. The finger or pointer chooses the list under it, even with
a grip at the edge of a wide card. The lifted card's centre chooses the gap
within that list. Releasing over a header or gutter uses the last gap the
drag reached. To highlight that column, bind
`reordertargetchange=highlight(col)` on each grouped list. Its action takes
the bound column and a boolean. The source becomes the target on lift. When
another list takes over, the old list receives `false` and the new list
receives `true`. Drop and cancel clear the highlight. Keyboard and
accessibility moves use the same signal. Give each grip no `press`, `pan`,
`pointerdown` or `key` of its own, so the host's keys (Space, the arrows,
Enter, Escape) work on it. The host draws the lifted row, holds the drop until
the move shows (a second at most) and scrolls the lists near their edges; do
not build card drags by hand. On the web and iOS, a quick swipe over a grip
scrolls and keeps the order, and the grip lifts once it is held (about half a
second), so a card that is its own grip leaves its column and the board
scrollable. With `touch-action="none"` on the grip, or on the card around it
where neither the grip nor anything between them is a scroll container, the
grip lifts as soon as it moves, as any grip does under a mouse. On iOS,
holding a grip inside a node with a `contextPopover` opens that menu and lifts
nothing, so give such a grip `touch-action="none"`, or keep the grip outside
the node with the menu. On Android, Linux and Windows, a grip in a
`reorderGroup` lifts on a move in any
direction. Lists nest one level deep; an inner vertical list needs a literal
`height` or `max-height`. Do not revive the removed legacy `item-height`
windowing mechanism. Rows inserted, removed or resized above what the reader
sees keep the reader's place, as CSS scroll anchoring does; a list at its start
stays there, so rows inserted on top show, and one following its end
(`scrollFollowEnd`) follows it. A scroll the app asks for (`scrollIntoView`,
either form, or an ordinary scroller's `scrollTop` write) owns its scroller
until it settles: while a smooth one runs, `scrollFollowEnd` moves nothing, even
when the same action turns it on, and once it rests the end is followed only if
it rests there, as after the reader's own scroll. Its `scroll` events report the
port as it moves, the first maybe still where it was, and its `scrollend` comes
once, where it rests, after a last `scroll` whose `scrollHeight - scrollTop -
clientHeight` is under a pixel at the end. On Linux, Windows and Android a virtualized list's
smooth scroll (a smooth keyed `scrollIntoView`, or a `scroll-behavior="smooth"` list
following its end) glides over 0.3 s, a later one retargets it, and the agent's clock
and reduced motion land it at once. A jump-to-latest control needs
nothing more than `scrollIntoView("transcript", lastId, block="end",
behavior="smooth")` with `scrollFollowEnd=true` left on. `block="end"` aligns
the row, not the list's end: a list with `padding-bottom` (room under a composer
or a status line) takes the same `scroll-padding-bottom`, and the last row's
`block="end"` is then the end. A row root may move where it paints
(`translate`, `rotate`, `scale`, a relative `top`/`left`, `z-index`: a lifted
row being dragged) and keeps its place in the list.

A virtualized list mounts only the rows near its port, and a screen reader
moves only through mounted rows. `keep-mounted=[first(ids), ids.at(-1)]`
names rows by key that stay mounted wherever the window is: a transcript's
first and last message, so VoiceOver moves from one to the other, or a row that
is playing. It takes up to 64 keys of the `for`'s key type (LLP 1010 §6.11).

A `button` is the platform's own control by default. A background, border or
radius, rich children, or a row/attribute/context the native control cannot
support makes it your bare box instead. Classes count after merging, and a
row or incompatible child on any conditional arm keeps the whole button bare.
Grouped-list row buttons and their detail accessories stay bare by default so
UIKit can read the cell's face; explicit `appearance="auto"` carries a custom native control.
`appearance="none"` explicitly asks for your box. `appearance="auto"` explicitly
asks for the platform's button and refuses unsupported rows or children. The
switch must resolve to a literal after class merging; use `if` with two
buttons to switch. Its first `text` is the title, its second is the subtitle, and
its one `image "symbol:…"` is the symbol. Raster faces need
`appearance="none"`: the graphical plan is shared, and macOS and Linux do not
paint a native raster face yet. These are semantic face data, not layout
children. An image-only face needs a nonempty `aria-label`. An image inside a
title's or a badge's text reads as the image's `aria-label`; an image with no label, or
one that is `aria-hidden` or not `visibility: visible`, reads as nothing. With
`flex-direction="row"` (or absent), an image before/after the texts is
leading/trailing; with `flex-direction="column"` it is top/bottom.

Native buttons admit `font-size`, `font-weight`, `color`, `white-space`,
`line-clamp` and `text-align` on the button or its texts; a text's own row wins.
Apple uses only rows authored there, including classes; absent rows leave the
platform's font and colour alone. The web inherits the page's font and colour.
Tab/menu projections keep their existing ancestor `text-transform` on the
projected title, which the face query reads as painted.
`white-space="nowrap"` asks for one truncated line, `line-clamp=N` caps wrapping,
and `text-align="start"` places the face at the start of its box. The symbol
admits its own `-exact-tint-color`, `font-size`, `font-weight` and
`-exact-symbol-rendering`; a non-template icon keeps its colours under `multicolor`.
Absent symbol rows follow the title. One exception: where iOS draws `buttonStyle="glass"`
as glass (iOS 26's design), UIKit keeps the symbol in the glass's own ink whatever the
title's `color`, and the symbol's own `-exact-tint-color` colours it. Its `width`,
`height` and `object-fit` are refused.
Apple rasterizes non-template icon SVGs into its asset catalog, so editing one
requires a native rebuild. Linux-hosted Apple builds use the installed Chromium
(`CHROME` can select it).

`gap` (or `column-gap` for a row, `row-gap` for a column) sets image-to-title
spacing. Absent means the platform's spacing, not zero; title-to-subtitle
spacing stays the platform's. `align-items` and `justify-content` accept only
`center`. `-exact-control-size` takes `mini`, `small`, `medium`, `large`;
`-exact-corner-style` takes `dynamic`, `small`, `medium`, `large`, `capsule`.
`-exact-corner-style` is admitted only on native buttons, including in a class;
`-exact-control-size` is admitted on native buttons, native `select` and
single-line `input` controls (directly, via classes, or in LLP 1139 `control`
parts alongside `accent-color`), and segmented controls (a `tablist` or
`radiogroup`, where `large` is SwiftUI's large segmented picker on iOS).
`textarea` and `appearance="none"` controls refuse `-exact-control-size`. On
macOS it maps to AppKit's `NSControl.controlSize` (`NSPopUpButton`,
`NSTextField`, `NSSecureTextField`, `NSSearchField`, `NSStepper`, `NSSlider`,
`NSDatePicker`, `NSSwitch`, checkbox and radio). On iOS and tvOS `select` maps
to `UIButton.Configuration.buttonSize`, while `UITextField` keeps Dynamic Type
`.body` (and other UIKit controls without a `controlSize` API keep their
platform size) as declared stand-ins. On the web, native `select` and
single-line `input` controls scale through `rem` under fine pointers, keep a
16 px focus font floor under `(pointer: coarse)` so Mobile Safari does not
auto-zoom, and preserve touch-target dimensions (44 px / 24 px / 20 px) on
sized controls under `(any-pointer: coarse)`. On painted hosts (Linux, Windows
and Android), `select` and single-line `input` typography and metrics scale by
`-exact-control-size` (preserving Android Material's 48 dp touch target).
Apple builds and hosts refuse `-exact-control-size` on `input type="file"`
(Apple presenters create no control for file inputs), and all native builds and
hosts refuse `-exact-control-size` on `input type="color"` (native hosts present
no color well); terminal and watchOS targets refuse `-exact-control-size` on
`select` and `input` at compile time.
With explicit `appearance="auto"`, `border-radius` sets the authored radius
and wins over the named corner style; under the default it makes the button bare.
`padding` and its longhands set content insets. Absent leaves the native
control's insets/corners alone.
On the Mac, an image-only `plain` or `borderless` button uses AppKit's push
button height at its control size as its default minimum width and height.
Authored dimensions and padding take precedence; its focus ring follows the image.
In a window toolbar or route header, either style gives the toolbar item a borderless button.

`pointer-events` takes `none` or `auto`. A disabled native button retains
its authored colours; bind `opacity` for authored dimming. It can open a
dialog or popover with `commandfor` and `command="show-modal"`,
`"show-popover"`, `"toggle-popover"`, or with `popovertarget`; targets may be
bound, and an empty target is no target. `href`, `action` and swipe attributes
remain refused. `-exact-enabled` transitions are not available.

## Menus, dialogs, and popovers

**Exact's menu rule** (LLP 1021): a row of a menu (`popover role="menu"`)
whose `popovertarget` (or `commandfor` with `command="show-popover"` or `"toggle-popover"`) names a
popover that is no menu opens it as if by the menu's own invoker (the button
that opened the menu, or the node its context menu opened on), as
`showPopover(id, source=)` does: not nested in the menu, so it stays open as the
menu closes on choose, beside where the menu came from. Write that popover
outside the menu: one written inside it is nested by where it is. A row naming
another menu opens its submenu, nested. The build notes each such row it can
see (literal ids, roles and actions: `lower-menu-row-popover`). Every other
row (a dialog's command, a custom one) keeps HTML's own activation. On the web
the rule takes the row as it is at the click: a press that changes a row from
naming a popover to naming something else still opens that popover, and one
changing it the other way leaves the popover nested.

On the web, a menu that a pointer opens highlights no row until the pointer or a key
moves to one, as on the Mac and iOS (a row with no button style, or any row under forced
colours, shows the browser's focus ring at once); a menu that a key opens highlights its focused row.
ArrowDown on a focused button that opens a closed menu opens it on its first usable row,
and ArrowUp opens it on its last, unless a `key` or `keycapture` handler prevents the key.
Until the page's input script has loaded, which on a page that wakes at the first interaction
is after that interaction, an arrow on a menu's button does nothing; Enter and Space wake the
page and open the menu. Otherwise a menu focuses its first usable row when it opens, or itself
when it has none, and returns focus to its invoker on dismissal or removal (to the control
focused before, when a context menu's source cannot take focus); focus that an authored handler
or `autofocus` set, or that a light dismissal moved, stays where it is.

On Linux and Windows, ArrowDown and ArrowUp at a menu's focused button open the menu on its
first and last row that is neither `disabled` nor `aria-disabled` (its own or the nearest
ancestor's that sets it), unless a `key` or `keycapture` handler prevents the key or moves the
focus; Enter and Space open it on that first row, and an `autofocus` row keeps the focus it took.
A menu that the Mac, iOS or Android shows keeps that platform's keys.

On the web, a `button` or `a[href]` row of a `role="menu"` with no role of its own
takes the role `menuitem`, as the rows of NSMenu and UIMenu are menu items. A role
you write on the row replaces it, and the agent's tree does not show the host's role.

On the Mac, an ordinary `button` row of a `role="menu"` or `role="menubar"` chooses on Return and Space as
a `menuitem` does, with no role written. A button in a popover nested in the menu keeps its
ordinary Return behaviour.

On macOS, iOS and the web, an action can call `showModal(id)` or `close(id)`
for a `dialog`. macOS and the web follow the invoker's modal focus path. On
iOS a confirmation opens as an alert. Bare `close()` closes the window.
A `dialog`'s `id` names one mounted dialog, as HTML `id`s are unique (LLP 1021):
the compiler refuses (`lower-duplicate-id`) a `dialog` `id` it knows at build (a
literal, or a template it folds to one) that can be mounted twice at once after
component expansion — two `dialog` elements not on exclusive arms of one `if` or
`match`, or one `dialog` under a `for` (such as a tab's stack). Give each dialog
its own `id` (a component takes it as a prop; under a `for`, build it from the
row's key like ``id=`edit-${e.id}` `` and pass the same string to `showModal`),
or move the `dialog` out of the repetition. An `id` computed at run time is
never refused. If two mounted elements do end up with one, `showModal`,
`close`, the popover commands and a button's `commandfor` or `popovertarget`
take the first in tree order on every host, as `document.getElementById` does,
and then act only if that element is one they act on. On every host an
action's command says so in the journal, for its `id` and for a popover
command's `source`. A button's `commandfor` or `popovertarget` journals
nothing, as in the browser.

On the Mac a `dialog` that is not a confirmation is a sheet on its window, as
iOS's is a sheet (LLP 1115.002 D7.2): AppKit centres it, dims the window under
it and keeps clicks from it. It is as large as its content, at most the
window's content area, and laid out as written (an authored `width` is used,
`width="100%"` is all of that area; its insets are not, since AppKit places
it). Escape and ⌘. close it, the one `buttonStyle="filled"` button answers
Return, `closedby="none"` leaves only its own buttons, and `closedby="any"`
also takes a click on the window behind it. A popover that is not a menu is
AppKit's popover beside its invoker (D7.3), with AppKit's arrow and material,
on the side its resolved `position-area` names. It opens above for `top …`,
on the left for `left …`, on the right for `right …`, and below otherwise.
`popover="auto"` closes on Escape, a click elsewhere or another window,
`popover="manual"` only by its own buttons. Write no surface for either: the
sheet and the popover are the platform's. A surface written in a `class` counts only
while that class is active: with `class=(on ? Card : Plain)`, the platform's surface
shows while the active class writes none, and follows the choice as `on` changes.
A surface written on the popover itself always wins. A popover of a dialog's is written
inside it, as in HTML (outside it, it is inert while the dialog is open). The Mac
driver paints both in the page by default. Launch with `--chrome platform`
to show the AppKit sheet or popover. In an open dialog, `state dialog`
reports `presentation` as `sheet` or `painted`. Use `screenshot sheet.png
window` to include the sheet and the dimmed parent window. The screenshot
reply lists the windows it drew in `attached`. Both presentations support
`tap`, `type` and `tree`.

`popover` takes HTML's four values — `""` (same as `"auto"`), `"auto"`, `"hint"`, or `"manual"`. The compiler refuses (`lower-attr-value`) another word, compared by exact spelling (so `"Hint"` is refused), written as a string literal (including a template whose interpolations fold to a constant before this check runs, such as `` `bogus` `` or `` `bo${tail()}` `` when `tail()` returns a constant), as a string literal among the attribute expression's result leaves (arms of `?:` or `match`, an ascription, a read `let`, or the result leaves of a `some(…)` leaf), or as a member when the expression's inferred type is an `enum` or `option<enum>`. A `popover` word the compiler reaches only through a name (a `derive`, a `fn` call, a binding, a runtime-interpolated template, or an enum a conditional widens to `string`), or as an `enum` or `option<enum>` member in a component nothing uses, is not checked at build; at run time on every host, HTML's four keywords match ASCII case-insensitively (so a runtime string `"Hint"` acts as `"hint"`) and words that match none of the four fall back to `"manual"` (HTML's invalid value default). Showing a `"hint"` hides open hints that are not its ancestors (those that hold it or its source) along with any `"auto"` popovers opened from inside a dismissed hint, leaving independent `"auto"` popovers (such as an open menu or select list) open; showing an `"auto"` popover hides open hints that are not its ancestors (when opened from inside a hint, it keeps its ancestor hints open and stacks with them) and leaves `"manual"` popovers open. On Apple hosts a `"hint"` is drawn in the window it was shown in (never as `NSPopover`, `NSMenu`, `UIMenu` or an alert) and takes no keyboard focus unless a descendant has `autofocus`. Both `"auto"` and `"hint"` light dismiss on a press outside and close on Escape (a browser without `"hint"` shows it as `"manual"`). On Android, a shell menu or select list opens in a focusable, touch-modal `PopupWindow` stacked above the activity canvas, so a `"hint"` that overlaps the popup is drawn behind it, and a touch outside the popup (including on a hint drawn beside it) reaches nothing of the page: it dismisses a menu or a select's own list, and does nothing at the list of a `<select>` shown in the `"manual"` state, so the page beside that list takes no touch or text until an option is chosen or `hidePopover` closes it. System Back and hardware Escape dismiss a newer hint first; at a manual select's list, Back then goes to the page.

`popover` also accepts an optional string. For example,
`popover=(expanded ? some("manual") : none)` keeps the same mounted box:
`some("manual")` adds the property, and `none` removes it. An empty string
still declares a popover; it does not restore inline layout. After setting
`expanded = true`, call `showPopover(id)` in the same action. Setting it back
to false closes the presentation and restores the box to its inline parent.
An iframe kept in that box, with the same `src`, retains its mounted guest.
Use explicit viewport bounds and admitted positioning for an expanded
box (`position="fixed"` is also supported across hosts, LLP 1083.001). A popover is laid
out against the viewport, as HTML's top layer is, also inside a Mac entry's content region:
a `width="50%"` popover is half the viewport, not half its owner. The
[resident iframe fixture](../scripts/fixtures/iframe-resident-popover.contract)
shows the complete enter/exit action and layout.

For an invoker popover with an authored CSS area, use
`position-try-fallbacks="flip-block, flip-inline, flip-block flip-inline"`.
A fresh opening takes the first fitting attempt, retaining the base if none fits.
An open popover keeps its chosen option while it fits, including across resize;
if none fits after movement, it keeps the current one. Commas separate
attempts; spaces combine flips, applied in the order written. `flip-start`
mirrors across the top-left/bottom-right diagonal (`bottom span-right` becomes
`right span-bottom`), so `flip-start flip-block` (right, ending at the
invoker's bottom) and `flip-block flip-start` (left) differ. `none` disables fallbacks. In a right-to-left document the diagonal runs from
the top-right corner, even when the popover has a different text direction.
With no fitting option, CSS shifts the box back into the window. A popover with
an authored `position` is absolute in the top layer and is held
only at the page's start edges (the top, and the left, or the right in a
right-to-left document), so it can run past the others. The web, painted Apple
layers, Linux, Windows and the full-screen terminal implement these flips; an
authored fallback row selects painted placement on macOS for a non-menu
popover, including when added while open. Removing the row restores platform
presentation and preserves focus and text selection. Painted platform menus
(Windows overlays and Android popup windows) keep platform placement for every
`position-area`, physical or logical. Where an Apple native surface takes a
preferred edge (AppKit popovers and menus, UIKit confirmation sheets), it
receives the resolved physical edge; UIKit chooses the placement of its system
menus.
Physical areas also accept `top span-left`, `bottom span-left`, `left`/`right` with `span-top`,
`span-bottom` or `span-all`, and the four `top|bottom left|right` corners,
and their logical twins (`block-start`, `block-end`, `inline-start`,
`inline-end`, and their `span-` forms), which resolve against the document's
`direction` (the top-layer initial containing block). Bare `start`/`end`,
`self-*`, `x-*`/`y-*`, other grid regions, reordered spellings, `flip-x`,
`flip-y`, named rules and area-dependent sizing are not implemented. Use zero
insets and default self-alignment for native parity.
Painted Apple, Linux, Windows and full-screen terminal invoker popovers are
sized in each option's region. An authored `position-area="none"` keeps the
viewport block; an authored `position="sticky"` keeps its ordinary layout.
Scrolling moves the selected option without changing its sizing region until
another option wins. Flips transform margins before percentages resolve there;
`flip-start` also exchanges `width`/`height`,
`min-width`/`min-height` and `max-width`/`max-height`.

For a viewport-wide card that follows its source vertically, leave
`position-area` unset and write `left=14 right=14 top="anchor(bottom)"`. Open
it with `showPopover(id, source=wordId)`, use `position-try-fallbacks="flip-block"`
to flip above the source when it overflows below, and use `margin-top` or
`margin-bottom` for a gap that follows the flip. Both web targets place these
insets natively, and every graphical native host (iOS, tvOS, macOS, Linux,
Windows, and author-painted cards on Android) places a non-menu card with
literal block `anchor()` insets against a box or inline-run source; terminal
entries refuse them. See
[Literal popover anchor insets](contract-grammar.md#literal-popover-anchor-insets).

A route with `navigationPresentation="modal"` is the same sheet on the Mac
(LLP 1115.002 D7.4), as large as its content (an authored `width` or `height`
is used; its `inset` is not), under the window's content area. Its `header`
is the sheet's own: the heading a title row at the top, and at the bottom
right the `id="back"` control (Cancel) and then the one prominent button
(`buttonStyle="filled"` or `"bordered-prominent"`), which answers Return.
Anything else in the header (a search field, a menu's button) stays in it, at
the top of the sheet. Escape and ⌘. go back as the `id="back"` control does;
`closedby` is a dialog's, and when a dismissal attempt is refused (`closedby="none"`
or a disabled Back control) the route's `cancel=action` runs while the sheet stays
open, so an edit sheet can ask to save or discard with `showModal`. A heading inside a pressable keeps the route painted
in the window, and `logs` says so. A `dialog`'s first-child `header` is its
sheet's rows the same way (LLP 1141.004 D6), the button that closes the dialog
(`command="close"`) as the Cancel; Escape stays the dialog's close request,
which fires `cancel`. `--chrome platform` shows the sheet: `tap
"add-save"` presses its button (`native: "NSButton"`), `back` dismisses it,
and `state navigation.sheet` names its title, its buttons and its size.

With no `buttonStyle` a button is the platform's default: plain tinted text on
iOS, a push button on macOS, bordered on the web. Say what the action is:
`buttonStyle="filled"` on the screen's main action, `"bordered"` on one that
must read as a button, nothing on a secondary or inline one; and
`destructive=true` on one that deletes, which iOS draws in the system red.
A round control that floats over content (a search or compose button in a corner, a
bookmark over a card) is `buttonStyle="glass"`, or `"prominent-glass"` filled with
the accent, with its symbol coloured by `-exact-tint-color`: iOS 26's own glass, not a
custom circle.
On Android, a button that holds only a symbol is Material's icon button: a round 40 dp
container around a 24 dp icon. With no `buttonStyle`, or with `plain`, it has no
container; `tinted` is tonal, `filled` is filled, and `bordered` or `gray` is outlined.
`aria-pressed` draws the toggle variant. A size or corner radius you write wins. Linux
and Windows keep their own look.
`buttonStyle` needs a native button; on a default button that comes out bare,
`lower-button-style` names the first reason and says to remove it or write
`appearance="none"` without `buttonStyle`. It is a styleable host-policy prop;
its names and allowable branches
are checked against `schema.json`'s `buttonStyles`. Backgrounds, borders,
shadows, filters, `font-family`, `overflow` and `direction` are refused with
`lower-button-style-attr`, naming a custom `button` as the alternative. A native button still takes size, place, opacity
and transform rows, and `-exact-layout-transition`: it takes its new size at
once and moves by its centre, so a button pinned by one edge that changes width
shows that edge off its place until the move settles. Hosts implementing the measure hook supply its fitting
size before the first frame, including height-for-width; hosts without it
keep the existing intrinsic-size report. Test the actual
platform look; macOS can report stand-ins for gap, subtitle and wrapping.
See [`controls.rs`](../contract/lower/src/controls.rs) for the checks.

**Prefer native controls.** Write the Contract form and each host draws its own
control; a hand-built lookalike (a painted switch, a row of buttons for tabs, a
drawn title bar) is a bug. [`apps/shelf`](../apps/shelf/app.contract) is the recipe
to copy for an iPhone app: tabs, a large title with a bar button and header search, a
segmented filter, rows that push, a long-press menu, swipe to delete, the system
alert, a sheet with Cancel and Save, pull to refresh, grouped lists, persistence and
fetch, with its tests, in roles and text styles only. `bun scripts/no-tells.mjs <app>`
lists any literal colour, font size or weight an app's `.contract` files still write. On iOS:

| Write | iOS draws |
| --- | --- |
| `button` (`buttonStyle`, native by default) | `UIButton` |
| `list appearance="auto" listStyle="inset-grouped"` of `section`s (`header`, rows, `footer`) | `UICollectionView` list, as Settings ([human guide](contract-for-humans.md#choosing-a-native-button)); a row of your own parts starts and ends at the cell's margin, as UIKit's own rows do, so write no padding at its ends. Android shows Material's list items, with no line between rows |
| the same, `listStyle="plain"`, each `section`'s `header` one letter (Contacts) | the list with UIKit's A–Z section index at its trailing edge, when every section has a row; sections above the letters (Favorites) stay out of it; a name that starts with no letter A–Z goes under `#`, not nowhere. Its headers pin as the list scrolls, over UIKit's blur; a `grouped` list's scroll away |
| the same, `listStyle="sidebar"`, a list of places to go (folders, sections) | UIKit's sidebar list (`.sidebar`) at every width: its ground, no separators; the web, the Mac and the painted hosts draw the plain list |
| a `section`'s `header` holding boxes of your own, not one `text`: `header` › `row gap=8 align-items="center"` › a sized `image` (or a box around one) and a `text` | UIKit's header holding your views (an avatar beside a name), laid out as you wrote them and starting at the cell's margin, so write no padding at its ends; a `padding-left` or `padding-right` you write is from the card's edge, as UIKit's header view spans the card (16 for a hand-built view pinned 16 inside it). Above and below them is UIKit's header inset, 10 points; `padding-top` and `padding-bottom` on the `header` replace it (12 for a hand-built header view's). Pinned in a plain list as a one-text header is, and one VoiceOver heading named by its texts (a header that holds a button keeps each part its own element). Several bare `text`s are refused: put them in a `row` or a `column`. A `footer` holds one `text` |
| `position="sticky" top=0` on a grouped list's section `header` | UIKit's header pinned to the list's top while its section's rows scroll under it (`pinToVisibleBounds`), as a plain list's are by default; unsaid, an inset grouped list's header scrolls away with its rows, as UIKit's does |
| `-exact-list-insets-reference`, `-exact-list-section-insets-reference` and `-exact-list-supplementary-insets-reference` on a grouped list, each one of `automatic`, `none`, `content-inset`, `safe-area`, `layout-margins`, `readable-content` | The region the list's layout, its sections, and their headers and footers are inset from, as UIKit's `contentInsetsReference` and `supplementaryContentInsetsReference` (`content-inset` is `none` on the list's layout). A reference the list stops saying returns to `automatic`. These forms are not layout and are not inherited |
| `-exact-list-cell-margins` and `-exact-list-background-insets` on a grouped list's row, each one to four lengths in `padding`'s order, with no percentages | The row's content margins (`directionalLayoutMargins`) and background insets (`backgroundInsets`), start and end resolved against the list's direction. A row that says neither keeps UIKit's choice |
| `list` with no `appearance`, its rows down the page (each child is a row) | a plain list's cells: UIKit's separators, the cell's grey ground while a row is pressed, the row selected under the screen it pushed. Draw none of it, and no inset either: a row's content stands at the cell's margin (16 at each end; UIKit's, 20 in an iPhone's landscape) where you write no padding, the row `border-box` (LLP 1138); write a padding to choose your own. The row is your box; a border you write on a row is yours and replaces the separator there (`border-bottom="none"`: none), and `appearance="none"` keeps rows of your own (a transcript, a feed of cards). The Mac shows a table, the web and the Linux desktop one line between rows, Android none (LLP 1115.000 D16) |
| `delete=remove(id)` on either list's row (`disabled` beside it: no delete) | the cell's swipe action Delete, which a full swipe performs (`contract vocab swipe`) |
| `input type="checkbox" switch` | `UISwitch`; under Android's Material look, Material 3's switch (52 by 32 dp track); in a grouped list's row, the row and its switch are one VoiceOver element, as a Settings row is, named by the row's `aria-label`, else the switch's, else the row's text; on Android, Linux and Windows the row is likewise one accessibility node with the switch's role and state, disabled with the switch, and a press on it flips the switch |
| `input type="radio"` (the radios of one `name` are a group) | the SF Symbols circle, filled at its centre when checked, at body size; in a grouped list's row no circle but the row's checkmark, which a tap on the row moves (LLP 1115.000 D13.2) |
| `input type="range"` (as wide as what holds it; in a `row`, `flex=1 min-width=0` beside its label) | `UISlider`. VoiceOver's swipe up or down moves it by a written `step`; with no `step`, by a twentieth of the span and at least 1; under `step="any"`, by a twentieth of the span. For a move of your own and a free drag (a seek bar: 10 s a swipe), write `step="any"` and a `key` handler that changes the value on the arrows and calls `preventDefault()`. The swipe is that keydown first, as a screen reader's step is on macOS, Android and Windows and as a keyboard's arrow is: ArrowRight raises and ArrowLeft lowers (swapped where the range's `direction` is `rtl`), and a prevented one leaves the move to the handler. In a test on iOS, `type "seek" key "ArrowRight"` (or `"ArrowLeft"`) is the swipe: the slider's own accessibility increment or decrement, whichever sends that key, with the slider's step where nothing prevents it. Its `down` and `up` halves are that step's keydown with the move, then its keyup, and `for <ms>` repeats the move as a held key does. A range with `appearance="none"` shows no `UISlider`, and the arrow at it is a keyboard's: its `key` handlers hear it and the host moves nothing. On the other hosts the same line is a keyboard's arrow, which runs the same handler; there a screen reader's step is covered by the host's own tests, and on a Mac with keyboard navigation off an arrow nothing prevents does not move the slider. On the web, VoiceOver in iOS Safari steps a range itself and sends no key |
| a box you draw with `role="slider"` or `"spinbutton"`, `aria-valuenow` (and `aria-valuemin`, `aria-valuemax`, `aria-valuetext`), `tabindex=0` and a `key` handler for the arrows | one adjustable element. VoiceOver's swipe up and down (and TalkBack's and Windows' adjust) are a keydown and keyup at it, as Safari sends them to an ARIA slider: ArrowUp and ArrowDown for a spin button or an `aria-orientation="vertical"` slider, else ArrowRight and ArrowLeft (swapped where the slider's `direction` is `rtl`). The handler changes the value, so a screen reader needs no − and + buttons |
| `aria-actions="reset"` on the spinbutton, with `button "Reset quantity" id="reset" press=reset` beside it | VoiceOver offers “Reset quantity” on the spinbutton alongside increment and decrement. Invoking it presses the button while the cursor stays on the spinbutton. A space-separated list offers multiple actions in order. Hidden, disabled and absent targets offer none. Browsers receive the attribute directly. Android exposes the actions to TalkBack. The Windows and Wayland trees carry them. Their AccessKit adapters currently leave these named actions unpublished. The terminal has no platform accessibility tree. |
| `input type="date"`, `"time"`, `"datetime-local"` | `UIDatePicker`; with an empty `value` its pill shows your `placeholder` (`placeholder="Add a date"`) or, with none, no words (LLP 1115.000 D13.1). An empty field stays empty until the person chooses: a `date`'s calendar opens with no day chosen, and a tap on a day, today included, writes it; a `time`'s or `datetime-local`'s picker opens on the current local time within `min`/`max`, and Done writes the time shown. Closing either untouched writes nothing (a `blur` handler hears it close). On macOS, typing, an arrow or Return accepts the field's displayed value; focus alone leaves it empty. The web shows the browser's own empty field. Android shows Material's filled field, the value as the phone writes dates and `placeholder` its floating label, and Material 3's picker, in the control's `accent-color` where it has one (LLP 1115.001.000) |
| `select` of `option`s (no wider than what holds it, however long its options) | a pop-up button with its menu |
| `progress value=done max=goal` (a goal, an upload; as wide as what holds it) | `UIProgressView`, tinted by `accent-color` (LLP 1116 D8); never a drawn track and fill |
| `progress` (no `value`) | `UIActivityIndicatorView`, `.large` from a 37-point box (LLP 1069.001); on Android Material's circular indicator, turning (LLP 1115.001 D9) |
| `popover="auto" role="menu"` of `button`s, opened by `popovertarget` (optional leading plain `text` or `aria-labelledby` child titles the menu; a row whose `popovertarget` names another menu: its submenu; one naming any other popover opens it from the menu's own invoker, Exact's menu rule; a `role="group"` box of rows with an `aria-label`: a titled section; other non-menu rows warn `lower-menu-shape` and fall back to a painted popover on Apple hosts) | `UIMenu`, nested; a section an inline `UIMenu(title:)` (LLP 1021). On Android's Material 3 dropdown menu, an explicitly written `background-color` (composited opaquely over the menu surface, with legible ink derived from its luminance) and a uniform circular `border-radius` (clamped to half the menu's shorter side) are honored on the popover container; with a `backdrop-filter` `blur()` beside a translucent `background-color`, the fill stays translucent and the menu's window blurs what is behind it (`Window.setBackgroundBlurRadius`, Android 12 and later; before that, or while the system's cross-window blur is off, as in battery saver, the fill is composited over the menu surface as without the blur; `saturate()` is not applied); `border`, `color`, `box-shadow`, `padding` and width stay Material's (LLP 1115.001 D10). A Material menu taller than its window is held to the window less 48 dp above and below (more where the system bars or a display cutout are taller) and scrolls: a drag past the touch slop scrolls the rows and chooses none, a tap chooses, and the arrow keys bring the focused row into view |
| `dialog role="alertdialog" aria-label="Remove book?"` of a `text`, its action(s) and one Cancel; two actions and no Cancel; or a `text` and one closing button alone | `UIAlertController(.alert)`: the label its title, the text its message; the one-button alert when it has no action (LLP 1115 D6; recipe [below](#a-confirmation)) |
| a `dialog` whose own `background-color` or `background-image` you write (your panel, your colours), of any rows | HTML's top layer (LLP 1035.001 D11): presented full screen over whatever is up, a sheet included, with no transition of UIKit's, laid out as written and centred in the window, over UIKit's 20% dimming (a `::backdrop` block's `background-color` in its place, below). Its `animation` is its entrance; removed by an `if`, it stays until its `-exact-exit-animation` ends. `closedby="any"` closes it on a tap outside its box, Escape and VoiceOver's escape are its close request, and a field in it is centred above the keyboard. A dialog held to its `max-height` scrolls to what overflows it, including what its descendants show past their own boxes, and a tap on a control in that overflow is never the backdrop's under `closedby="any"`. The dialog takes its session's theme and tint, and a live theme edit retints it and keeps the dimming. A box in the page with `z-index` stays under every sheet: use this |
| any other `dialog` (a field, Save, Cancel), opened by `showModal(id)` or a button's `command="show-modal"` | a sheet as tall as its content, up to the large detent, its content laid out as written and centred across it. The `dialog` has `fit-content` width, as in HTML. Put `width="100%" box-sizing="border-box"` on the `dialog` itself to fill the sheet between its side insets; a percentage width on a child alone resolves against the dialog's width. `close(id)`, its `command="close"` button or a swipe down closes it. `closedby="none"` refuses the swipe, `"any"` also takes a tap on the page behind, and a dismissal the person made fires `cancel` (LLP 1115.000 D11.5). A `header` as its first child is the sheet's bar, below |
| a `dialog` of that kind whose first child is a `header` of one heading, the text after it and buttons | a sheet in a navigation controller, as a hand-built form sheet is (LLP 1141.004 D6): the heading the bar's title (large at `aria-level=1`), the text after it the subtitle, its buttons before the heading leading and those after it trailing, a `buttonStyle="filled"` one prominent; a button that only closes the dialog (`commandfor` naming it, `command="close"`) is an item, its Cancel. A header that also holds a search field, a tablist, a readout or anything the bar has no item for stays in the dialog as written |
| `role="tablist"`: each tab a symbol over a label / one text or image | `UITabBar` / `UISegmentedControl`, the tablist at least its native height unless `min-height` says otherwise (LLP 1059) |
| `role="radiogroup"` of `button role="radio" aria-checked=…`, each one text or image (a value chosen from a few) | `UISegmentedControl`, as a tablist's; never a tab bar (LLP 1116.004 D5.2). Android draws Material's segmented buttons (two or more radios: equal shares of the row, the checked one filled with a check), and the Linux desktop and Windows the web's track with the checked radio raised on it. Keys of your own design: a radio that paints itself (its own background, border or radius, LLP 1104 D2), or `appearance="none"` on the `radiogroup`, keeps its buttons as you paint them; on the web, iOS, the Mac and the painted hosts (Linux, Windows and Android’s reader), the group keeps one Tab stop (the checked eligible radio, else the first) and arrow keys that press the next or previous eligible radio (Left and Right swapped right to left); on tvOS the focus engine moves between them |
| a route whose first child is a `header` holding one heading (`text role="heading"`; an `aria-level` alone is not one), a text after it and its buttons | the navigation bar. A level-1 heading (`aria-level=1`) is a large title, in a sheet too. Other levels give an inline title. The first text after the heading in the title's group is the subtitle ("Tabs and stacks") |
| a readout of that header, outside a box around the heading (`role="status"`: words, symbols, dots and one `progress`) | an item on its side of the heading: `UIBarButtonItem(customView:)` holding the element's own views, laid out as written and live (LLP 1141.004), in the bar's type and ink where it says none, with no glass (`backgroundMaterial` its own) and in UIKit's "⋯" menu its name, dimmed. Any other element there (a spinner or a picture alone, a second text with words, a switch) fails the build of an app that ships iOS (`lower-header-item`), naming the repair. Android's top app bar and tvOS's bar leave a readout out, and the Mac draws the header in the page for one holding a spinner (warning `header-item-left-out` for the targets an app ships); an automatic size at most a third of the bar wide and 44 points high; desktop Linux and the web draw the header as written |
| a route whose first child is a `header` holding buttons and no heading (readouts, a search field, a tablist and plain boxes around them too, nothing else) | the navigation bar with no title, its buttons trailing and the root's `navigationBack` control leading; a text or an image in it keeps the whole header in the page (`lower-header-no-bar`); that includes a `text` with no words used as a spacer, so write a spacer as `view flex=1` |
| a pushed route with no such `header` | a bar holding the system Back button alone (LLP 1115.000 D5.2) |
| a route with `navigationBar="none"` | no navigation bar: a full-bleed screen that draws its own way back; the edge swipe still goes back unless the route's control named by `navigationBack` is disabled; [disable that control during a run](recipes/navigation-stack.md) to refuse Back |
| a route with `navigationPresentation="modal"` | a sheet |
| a route with `navigationPresentation="popover"` | on the web, the browser's own popover (`popover="auto"`, or `"manual"` for `closedby="none"`) beside its drawn anchor, with no scrim and the page under it live; under `auto` a press outside or Escape goes Back once. Without the Popover API, anchor positioning or a drawn anchor outside the route, or while another presentation covers it, the web draws the same sheet as a `modal` route |
| a route pushed while a sheet is on top, with no `navigationPresentation` of its own | pushed inside the sheet, with the system Back (on the web, Escape also goes Back within the sheet); the sheet's swipe down, or a tap behind a `closedby="any"` one, closes the sheet with every route pushed inside it |
| a sheet route with `navigationInspector=true` | an expanded split's inspector column beside the detail, iOS 26 (LLP 1127 §7; no decision yet); on the web, a trailing 320 px column with no scrim beside a wide split, when the stack's box is at least the detail's start plus 640 px wide; on macOS, AppKit's trailing inspector column, with no sheet opened; a sheet at a compact or narrow width and on other hosts |

On iOS, a system dialog sheet can use the same resting heights as a modal route.
For a form that opens tall and can be dragged down to half height, write
`navigationDetent="medium large" navigationInitialDetent="large"` on the
`dialog`. A sheet with several heights shows a grabber by default.
`navigationGrabber="visible"` or `"hidden"` chooses its visibility.
A dialog that omits `navigationDetent` fits its content.
A dialog's sheet with no ground written by the theme is UIKit's glass while it rests
below its large detent in a compact width, as a modal route's sheet is, and the system
background otherwise. A dialog that fits its content rests below that detent, so in a
compact width it is glass. A dialog that paints its own surface keeps that surface.

A native `select` fits its widest option by default, as on the web
(LLP 1069.001 D3). Write `field-sizing="content"` to fit the shown value, as a
UIKit pop-up button does, on either Apple host or the web. These are intrinsic sizes; authored widths and
minimum or maximum widths still size the control's layout box.

What lies over the page beneath a modal `dialog` is the platform's dim:
UIKit's beneath a sheet or the top layer, the web's and the painted hosts'
scrim. To colour it, write CSS's `::backdrop` as a block under the `dialog`
(its value may compute) or in a `style`; its `background-color` has its own
alpha, so `transparent` lays nothing over the page and a full-window panel
that paints its own dim is not dimmed twice. Its `backdrop-filter` filters
the whole window beneath that colour. Both come and go with the dialog, fading
where the platform fades its dim (LLP 1035.001 D11; `contract vocab
::backdrop`):

```contract
component App
  view
    column
      button command="show-modal" commandfor="panel"
        text "Open"
      dialog id="panel" width="100%" height="100%" background-color="#0000008C"
        ::backdrop
          background-color="transparent"
        text "Panel" background-color="#14171D" color="#FFFFFF" padding=24
```

A grouped list section's `box-shadow`, including class and state values, paints
around its card, excluding the header and footer. A section without a card
(`background-color="transparent"`) refuses a shadow. Shadow changes support
`transition`; keyframe shadow animation on a grouped section is not supported
yet and fails the build. If shadow keyframes are declared, a grouped section's
animation must name its keyframes with a literal or a choice of literals so the
compiler can check them; their timing may be computed, and an animation may
be absent. Animations that do not set `box-shadow` remain on the section. On
iPad, pointer hover over a grouped section does not activate its `:hover` shadow;
forwarding from UIKit’s visible cells, header and footer is not implemented yet.

On macOS, date, time and datetime-local controls are default Tab stops whatever
the system's Keyboard navigation setting, as `NSDatePicker` is; a select is one
only with the setting on, as `NSPopUpButton` is. `tabindex=0` makes any of them a
stop in both modes. Their native control owns focus and editing keys;
`focus`/`blur` and cancellable `key` handlers still address the Contract node.
Disabled, inert and hidden controls stay out of the loop; `tabindex=-1` allows
explicit focus while excluding sequential focus.

`contract vocab <name>` lists each one's props.

## Route scrolling, header bars, and images

A route does not scroll by
itself: its content goes in a `scroll`, `list` or `overflow-y="auto"` box, which is
the bar's scroller with nothing written (`navigationScroll` names another; "Routes
and web documents"). On Apple, `logs` journals `route-overflow` when the active
route's in-flow content, with the route's bottom padding, passes the route's padding
edge and nothing scrolls it into view. The route's own scroller does; so does the
navigation root's or the native document scroll, for content past the route's border
box, unless the route clips it or sits in a native block of its own. It checks after
first pixel once native layout settles at the window's layout size, leaving smaller
sheet and keyboard offers out. Full-window modals are checked too. A fitting layout
clears suppression so later overflow is reported again.

A sheet's swipe down and a pushed screen's edge swipe press the
route's enabled control whose `id` is the root's `navigationBack`, or, when the route
has none, one outside every route (a header the screens share).
`navigationBack` names that control's `id`, not its action: for example,
`navigationBack="close"` with `button id="close" press=back`. A literal name that
no element in the expanded view has as its `id` earns warning
`lower-navigation-back-id`. A computed name, any computed element id or an
unexpanded component prevents this check. A
matching id somewhere in the view does not prove that Back can reach it: a
control only on an inactive route is not pressed from the active one.
Naming a control is optional:
the navigation root is the app view's first element, and `navigationKey` alone there names none. The agent's
`back` presses it too, as Escape does on a Mac sheet. When a sheet's swipe down should not do what its
Cancel does (Cancel reverts the edits, a swipe down keeps them), give Cancel another `id`:
a swipe down then dismisses without pressing it, and on the Mac Cancel stays in the header,
out of the sheet's Cancel slot. A route with no such
control still has the platform's back button, edge swipe and swipe down (and the
browser's Back): they go back through the root's `navigate` handler with the location
beneath (`nav = go(nav, url)` pops to it), or, with no handler, the runner pops the
router itself, as `nav = back(nav)` would (LLP 1115 D5). On the web the browser's
Forward and a `link` to a declared route do the same with no handler: the runner goes
there itself, as `nav = go(nav, url)` would (LLP 1115.000 D4.3); a native host's link
still needs the handler. On the web (both targets, with or without a navigation root),
`go` outside a traversal follows without popping to a visit beneath on the selected
stack: a link to the exact location shown adds no entry (an explicit fragment can still
reveal its target), another fragment on the top visit updates that visit in place
(adding a browser history entry that shares the visit), a link to another tab's top
selects that tab, and any other link (including one to an earlier visit beneath on the
selected stack) pushes a fresh visit and adds a history entry while `back(nav)` still
pops; native hosts keep `go`'s pop everywhere. On the web, a Back or Forward to a
paired entry (one this document wrote, or an earlier same-document entry verified on
reload by its Navigation API key, canonical location, and recorded tab) carries its
visit on both targets (with or without a navigation root), while an unpaired entry
supplies its location. `go` to a paired entry's location in answer to it returns to
that visit at the entry's whole location, not the nearest one at the URL, and makes a
visit Back dropped again where the entry had it, while fragment entries can share a
visit (LLP 1038 §3, D7).
On both web targets, a move to another path in a page with no navigation root closes an
open `popover="auto"` or `popover="hint"`, a menu included, as a browser's load of that
page shows none; the move itself closes no `popover="manual"` and no `dialog`, and a
move to another query or fragment closes none; a popover whose opener leaves the screen
closes there as anywhere. A native host's Forward goes to the nearest location that Back
left, as a browser's does. When the handler's `go` pops to an earlier visit at that
location, the visits it pops are not offered to a later Forward. A web page reloaded on
a deep route replays the readable earlier same-document locations before it with
`follow` (applying the same current-location, fragment, and tab-top rules) so repeated
URLs on the selected stack stay distinct visits; when the Navigation API lists keys for
those entries and the reloaded entry's recorded tab agrees with the rebuilt tab, each
matching entry on the selected stack pairs with its reconstructed visit once a
traversal verifies its Navigation API key, canonical location, and recorded tab, so
browser Back and Forward jumps return to that visit and the app bar's Back steps back
to the entry beneath rather than pushing one, while unpaired entries (missing key,
mismatched tab, or before a fragment split) deliver by location (games, on the wasm
target, launch with the URL's chain alone). A declared but disabled
control refuses them, as does `closedby="none"` on a sheet; when a presented
route refuses a user dismissal attempt (swipe down on iOS, Escape/⌘. on macOS,
scrim tap, downward drag, or refused Back on Android, or Escape, outside click,
or Back on the web), the route's `cancel=action` runs while the sheet stays open
so the app can open an `alertdialog` over it. Where the app's own Back and
Forward go less far than its router (a palette open over the page, a history capped at
so many visits), bind the root's `navigationHistory` to the ways it offers now (`"back
forward"`, the default, `"back"`, `"forward"` or `"none"`): on the Mac a way withheld is
no swipe, menu item or mouse button (`contract vocab navigationHistory`). A route whose scroller opens
with a full-bleed picture says `navigationBar="transparent"`: iOS draws its bar clear at
the scroller's top and insets nothing, so the picture sits under the bar as under a fixed
transparent header on the web, and the bar's material comes as the content scrolls.
At the clear edge, the iOS bar's empty areas let touches reach the page; its title,
Back and bar items keep their touches. Once scrolled, its material's band takes touches,
as does a visible background supplied by a native hatch.
To keep foreground controls below it, pad the hero's content with
`padding-top="var(--exact-safe-area-inset-top)"`, or capture the inset on the
route (`--bar-top="var(--exact-safe-area-inset-top)"`) and place controls with
`top="var(--bar-top)"` (setting `top` to the box's own inset on a `relative`,
`absolute` or `fixed` box warns `lower-value-moves-reader`; a read that only the
web can reach is not warned, because browsers resolve it by CSS inheritance).
`var(--exact-safe-area-inset-top)` reads the route's safe area, including its
bar; `env(safe-area-inset-top)` stays 0 under `viewport-fit="auto"`. A box in a
vertical scroller that reads that inset live under a large title follows the bar
as the title collapses, so its content moves twice as far as the finger; the
build names such a box (`lower-safe-area-observed-max`). Put
`-exact-safe-area-track="observed-max"` on that box (or, for a capture like
`--bar-top`, on the element declaring the capture) to hold the largest band the
route has had in its current bars, title mode, size class, orientation and
window size; `exactGeometry` still reads the band as it is.
`-exact-safe-area-bar` makes a box a bar on one edge: `none`, or an edge (`top`, `right`, `bottom`, `left`,
`start` or `end`), then `edge-effect` and `region` if wanted, in that order, as in `bottom edge-effect`; any
other value is refused with `lower-attr-value`. With `region`, a bar of an owner's root on iOS 27.1 and later
lies on UIKit's bar layout region for its edge (`UIView.LayoutRegion.bar(onEdge:extent:)`), between the
region's sides and past earlier bars on that edge, reserving only how far it reaches past what is reserved
before it; before iOS 27.1 and on the other native hosts it lies as any bar. The web has
no counterpart for `-exact-safe-area-bar` or `-exact-safe-area-track` and writes no CSS for them; the JS build warns
once for each that an app sets to anything but its initial value.
A route that does not scroll (a game's canvas at `inset=0`, `width="100%" height="100%"`) is
likewise drawn from the screen's top edge, its bar items floating over it. On a pushed iOS
route under the platform bar, the declared Back control's text becomes the bar's back button title
beside the bar's own chevron (no text shows the chevron alone), so label it `Recipes`,
not `‹ Recipes`. With no such control the back button is UIKit's default, which since
iOS 26 is the chevron alone, the previous title unshown, as in a hand-built app; a title
there is the control's text, said.

Inside a route's `header`, wrap related bar buttons in a `row role="group"`.
iOS 26 keeps each explicit group's buttons on one shared glass background and
separates adjacent groups with UIKit's fixed-space item. Ungrouped buttons keep
the existing platform default. `buttonStyle="glass"` on a bar button gives it a
glass capsule of its own (`sharesBackground = false`), one for each button so styled. The wrappers remain ordinary layout on the web;
this adds no spacing value or custom button face.

A heading of only white space is no title on iOS, and a large title that starts empty
takes no height. To keep that height while the words load, write the heading as
`text "\u{200B}" role="heading" aria-level=1 color="transparent"`, the colour on the
heading itself (UIKit draws U+200B alone as quotation marks), and drop the colour when
the words arrive. Before iOS 26 a route pushed over it with no back control of its own
shows that title on its Back button.

The bar shows the title, one search field, one tablist, buttons and readouts.
From a box around the heading, it shows the title (the heading, symbols beside it in
its own row, the first text after it in the title's group and an avatar before it)
and the box's buttons and readouts. A readout (`role="status"`) is the only item drawn
as written. An unsupported element outside the heading's box fails the build of an
app that ships iOS (`lower-header-item`). A menu or `dialog` written in the header
is its opener's, as on the web, not bar buttons.
UIKit places the search field. Where it sets the field under the title (on an iPhone: a
tab app, and before iOS 26 a single stack too), the field scrolls away with the content
while it is empty, as UIKit's does; `position="sticky" top=0` on the `input` keeps it in
view (React Navigation's `hideWhenScrolling={false}`). Where it sets it in a bar (a
single stack's bottom bar on an iPhone from iOS 26, the navigation bar's row at regular
width), the search stays. The route's scroller runs under the bars wherever its menus,
popovers and `dialog`s are written: they take no place in its flow.
The agent paints the authored header by default, but marks such a node in `tree` and
`screenshot`, and an `expect` or `tap` on it fails, saying so. A `testId` on a bar
button, the search field, a segment or a tab is its `accessibilityIdentifier`, which
XCUITest and Maestro address.

Say what a thing is and leave how it looks unsaid: no `background-color`, `height`,
`font-size` or `padding` on these, or the host draws your box instead of its
control (LLP 1115). Worked forms, each compiled:

```text
// The navigation bar: buttons before the heading are leading items, after it
// trailing; a popovertarget button is a menu item (⋯), a search input the bar's
// search field, a tablist the segmented title.
column navigationKey=`${e.id}` navigationScroll="inbox-list" position="absolute" inset=0 display="flex" flex-direction="column"
  header
    text "Inbox" role="heading" aria-level=1
    row role="tablist"
      button role="tab" aria-selected=(filter == "all") press=show("all")
        text "All"
      button role="tab" aria-selected=(filter == "unread") press=show("unread")
        text "Unread"
    input type="search" value=query input=search placeholder="Search"
    button popovertarget="inbox-menu" aria-label="More"
      image "symbol:more"
    button press=compose aria-label="Compose"
      image "symbol:compose"
  column id="inbox-menu" popover="auto" role="menu"
    button press=compose
      text "New Message"
  // Pull to refresh: a `refresh` handler on the scroller; `refreshing` holds the
  // spinner until the reload settles. A row's `delete=` is its swipe to delete.
  // A first load is a `progress` beside the list while it has no rows, never in a
  // row: a spinner inside a cell is something a hand-built iOS list never shows.
  list id="inbox-list" refresh=reload refreshing=pending(items) flex=1 min-height=0
    for m in items key=m.id
      button press=open(m.id) delete=remove(m.id)
        text m.title

// A subtitle: the first text after the heading (UIKit's own on iOS 26).
column navigationKey=`${e.id}` navigationScroll="list" position="absolute" inset=0 display="flex" flex-direction="column"
  header
    text "Shopping List" role="heading" aria-level=1
    text `${left} ${left == 1 ? "item" : "items"} left`
    button press=add aria-label="Add Item"
      image "symbol:add"
  scroll id="list" flex=1 min-height=0
    …

// A sheet's bar: Cancel is the root's navigationBack control, which a swipe down and the
// agent's `back` press; Done trails.
column navigationKey=`${e.id}` navigationPresentation="modal" navigationScroll="form" position="absolute" inset=0 display="flex" flex-direction="column"
  header
    button id="back" press=back
      text "Cancel"
    text "New Message" role="heading"
    button press=save
      text "Done"
  scroll id="form" flex=1 min-height=0
    …
```

`action reload` is `refresh items`; `pending(items)` is true while it runs.
A segmented control in the content chooses a value or switches panels: a value
from two to five (a preset, units, a period, a filter) is a `row role="radiogroup"` of
`button role="radio" aria-checked=…`, each pressing its value (the web and painted hosts give it
arrow keys and one Tab stop); switching panels, a `row role="tablist"` of text tabs
outside the header. A list row's `delete=action` is its swipe to delete, UIKit's on
iOS (`contract vocab swipe`). Other swipe actions are a hand-written swipe row, a
`scroll` laid out as a row (`display="flex"`) whose content iOS needs exactly the
scroll's size ([pitfalls](agent-pitfalls.md), "A hand-written swipe row shows its
buttons under the row"). Its swipe actions
are UIKit's, drawn by UIKit (rounded on iOS 26 and later) whatever the buttons
paint; when every control the row names says `appearance="none"`, the paint is
kept instead, in a grouped list too: the row swipes by its own scroll, as on
the web, with one row open at a time (any other swipe row's opening closes it,
and its drag closes the other's, a grouped list's row included; a touch elsewhere
in the scroll that holds it, or that scroll's drag, closes it, and the tap that
closes it presses nothing, as in a UIKit table),
a full swipe past half the row pressing the outermost action
(a haptic as it arms), and each action a VoiceOver custom action of the row's
content. A revealed row stays open while a pushed screen covers it and after the
pop, as a UIKit table's does; a row that opens on the pushed screen leaves the
covered one open, and each screen has at most one open row.

An `image` source is the same string on every host: a path under the app's
`assets/`, an `http(s)` URL, `symbol:<role>` (the roles are
[`schema.json`](../kernel/tables/schema.json)'s `symbols`; a player's are `play`,
`pause`, their `-fill`s, `skip-back-15`, `skip-forward-15`, `skip-back-30`,
`skip-forward-30`, `speaker`, `speaker-mute` and `moon`; an unknown literal role
is refused with the list, while a computed non-empty one (`` `symbol:${name}` ``)
that is no role, icon token or `sf/` name draws nothing and is journalled by
graphical hosts as `image symbol:<name> refused: unknown symbol role` when an
image takes it), `symbol:sf/<name>` (an SF Symbol by its Apple name: drawn on
Apple only, blank on the web and Linux, where `layout` reports
`reason: "platform"`; a build of an app that ships either warns, its first use
with the repair and each later one in a line; a tab or button that must show
everywhere takes a role or an icon token), an `app:/data|cache|tmp/…` file
(a picked photo, or one the data module kept with `storage.fs`; it shows after a
relaunch too), or a `data:` URL of at most 1 MiB, past which every host shows
nothing (the web and Apple journal `image refused`).

An `iframe` of a page under `assets/` or `deck/` is given an `app:/cache` or
`app:/tmp` file its `src` names in its query, encoded as any query value is:
`` src=`assets/viewer/index.html?file=${encodeURIComponent(path)}` ``. The page
reads `new URLSearchParams(location.search).get('file')` and gets a URL it can
fetch, of any size, until the frame's `src` changes. A value naming `app:/data`, a
link or a missing file is emptied (`file=`), the frame loads as usual, and the host
logs why; copy the file into `app:/cache` first. An HTML, SVG or XML file is given
as `application/octet-stream`, so it never runs as the app: read its bytes, into a
Blob of your own for an SVG `img`, or into a `srcdoc` frame under a `sandbox`
without `allow-same-origin` for HTML. The web, macOS and iOS give files; Android
does not (LLP 1020.001 D7). Shrink a picked or dropped photo for an upload limit with
`storage.fs.compressImage(path, to, {maxDimension, maxBytes})`, which writes an
upright JPEG with no location metadata (`quality`, 0 to 1, sets its quality, with
or without `maxBytes`; `type: "image/png"` writes a PNG that keeps transparency; [Exact developer reference](reference.md#shrink-a-picked-image-for-upload-storagefscompressimage));
Linux answers `unsupported`. Save an edit (a turn, a flip, a crop, a size) with
`storage.fs.transformImage(path, to, {rotate, crop})`, which keeps the photo's colour,
HDR and metadata where the host can and says what it wrote
([Exact developer reference](reference.md#save-an-edit-of-a-photo-storagefstransformimage));
`compressImage` takes `rotate`, `flip` and `crop` too. Upload a file with `fetch(url, {method: "POST", headers:
{"content-type": "image/jpeg"}, exactBodyFrom: path})`, not `readFile` then `body`: the host
streams the file from disk as it sends (under `fs.read`, with no size bound except 64 MiB on the
web for a file the app wrote itself), so a 2 MB photo never passes through the answer's 100 ms step
and a long video costs no memory; a missing or denied file rejects the fetch, naming why. To show an
upload's percentage while the person goes on, make it a resource's stream with `exactUploadProgress: true`
(put the body in `init`, as `body` or `exactBodyFrom`; on the web such a stream refuses a
`Request` that carries its own body, which the browser holds as a ReadableStream):
its mapper gets `progress` (`loaded` of `total` bytes sent), then `load` with the reply's `status`, and no
answer waits for it. It is asked once for its arguments while the app runs, across a reload too, though not the
web JS target's development reload (a refresh or store write never sends it again, and one cut off after it began
comes back failed, `interrupted`), so a retry puts an attempt number in its arguments and in its URL or a header:
new arguments that make the same request keep the running upload. A launch starts afresh and sends again an upload the view still shows, so record what it answered (the
server's id for the attachment) in the store and stop showing the resource once you have it
([Exact developer reference](reference.md), "An upload that tells its progress"). Download a file with
`fetch(url, {exactBodyTo: path})`, not `arrayBuffer()` then `writeFile`: the host writes a 2xx body into the
file as it arrives (under `fs.write`, at most 1 GiB), so a large file never enters the engine's 64 MiB heap;
`response.exactBodyTo.bytes` is its size, and a reply that is not 2xx leaves the file untouched and reads as
usual. To read slices of a file past `readFile`'s 12,582,900-byte limit (such as a ZIP directory or chunks of a large archive), call
`storage.fs.readRange(path, position, length, { expect }?)` (or Rust `"fs.readRange"` with `{"path", "position", "length", "expect"?}`) under `fs.read`:
`position` is in `0..=2^53 - 1`, `length` is in `0..=12,582,900` (refused upfront if larger, never shortened), EOF returns fewer or zero bytes, and optional `expect: { modifiedMs, size }` checks the opened file on any path and rejects with `ECHANGED` on mismatch. Keep a picked photo by copying it to
`app:/data` and answering that path; never tell hosts apart in the data module
(`HermesInternal`) to choose a source
(LLP 1069.002 D7, LLP 1011 §2).

An `image` hears HTML `<img>`'s two events, once per source, on every host: `load=` when the picture
is ready, and `error=` when it does not
load. An action given to `load=` may take one more parameter, an `ImageLoadEvent` with
`naturalWidth` and `naturalHeight` (`action loaded(e: ImageLoadEvent)`): the size of the source that
loaded, in CSS pixels, so a cropper needs no hidden copy measured with `resize=`. Natively it is the
size the host laid the picture out by: a raster's pixels turned as its EXIF orientation says (Linux,
Windows, Android and the terminal do not read a PNG's `eXIf`), never a reduced decode's; for an SVG
with a `viewBox` and no size the `viewBox`'s, and for one with neither 300 by 150. The web gives the
browser's `naturalWidth` and `naturalHeight`: 300 by 150 for an SVG with neither too, but for one with
a `viewBox` and no size browsers differ (only the ratio is portable), and where a side is 0 it gives
the size the image's box was laid out at. An `iframe`'s and a native module's `load` hand no record
(LLP 1011 §2).
On the native hosts a picture under `display: none` is not decoded: it
fires `load` once its bytes are there and its natural size is read, so one kept hidden until its `load`
still shows, and if its decode then fails where it shows it is left empty with nothing more fired; a package's
picture is the exception, waiting without asking its implementation until it shows and firing `load` when it
is drawn. A new source that fails for good leaves the picture empty, not showing the one before it (LLP 1145 D5).
The `error` comes with a `message` that says why (`error=failed` runs `action failed(message:
string)`; `error=failed("icon")` passes `"icon"` before it). Natively the
message is the reason (`HTTP 404`, `Could not connect to the server.`, `not an image
format this host decodes`, or on the painted hosts `too large for the image budget: needs N bytes, budget M` when a decode exceeds the image session's budget), and a link it quotes has no query; on the painted hosts each terminal raster refusal also writes one redacted `image <source>: <reason>` line to the session journal per source assignment; the browser gives none, so the web says `the image did
not load`. On every native host a download that asking again may mend (the network, a lookup, TLS, a timeout, the spool,
a 5xx, 408 or 429, an empty body) is asked again while the picture is on screen, after 1, 2, 4, 8, 16 and 30 s
and never sooner than `Retry-After`, so its `error` comes once those are spent (about a minute of
waits, plus the downloads and any `Retry-After`), and one that fails off screen errs only after it has shown (LLP 1011 §4). A symbol fires neither. What each host's fetch of an `http(s)` source
sends, follows and accepts is LLP 1011's: macOS and iOS send no cookie and no
`Referer`, follow redirects to any host (within App Transport Security), take a
body up to 64 MiB whatever its `Content-Type` and its status, as a browser's `<img>` does
(a 404 that is an image draws; one that is not is `HTTP 404`), and keep an HTTP cache on disk;
the painted hosts (Android, Linux, Windows) keep one too, up to 64 MiB in an `image-cache`
directory beside the app's `app:/cache`, so a remote image survives a launch, and Android 14
and later downloads `https` images over one HTTP/2 connection for each origin (older Android
uses HTTP/1.1);
the web is the browser's `<img>` (its cookies and `Referer` rules, no size cap). Every
graphical host draws PNG, JPEG, GIF and WebP. Apple also draws HEIF and AVIF through
ImageIO; Android draws HEIF (Android 10, API 29, and later) and AVIF (Android 12, API 31,
and later) through Android's platform decoder (`AImageDecoder` on API 30+, `ImageDecoder`
on API 29), which supplies natural dimensions, orientation, scaling and primary-item
selection; Windows also draws BMP and ICO; Linux and Windows do not decode HEIF or AVIF. Apple
and Linux also draw SVG images, with scripts, external references and animation dropped.
The compiler checks literal `assets/…svg` and `deck/…svg` image sources with that parser:
a dropped construct warns at the source; a refused file fails a build that ships a native
target. Editing or creating a named file rebuilds the plan. Raster bytes keep their format
even under an `.svg` name.
Files unavailable at build, and remote, `app:/` or computed SVG sources, are checked at
run time. A tinted remote image on the web
needs CORS headers, or it is an `error` too. A terminal entry reads a PNG from a path
beneath its own directory, an absolute path or a `data:` URL, a regular file of at most
64 MiB; it downloads nothing and has no app directories yet, so an `http(s)` or `app:/`
source is an `error` there. A drive sees both after `clock +<ms>
real`; `clock settle` can return just before them.

## Composite widgets

A composite widget's focus and keys come from its structure — a built-in tag or an ARIA
`role` — rather than focus-behaviour attributes or traversal commands (LLP 1115,
LLP 1166.000). On the web, macOS, iOS and Android off a TV (with a hardware keyboard),
Linux and Windows, a painted `radiogroup`, `tablist` or `menu` follows one kernel table
(`roles` in [`schema.json`](../kernel/tables/schema.json), held to
[`role-key-cases.json`](../kernel/tables/role-key-cases.json)) for its members, arrow keys,
wrapping, right-to-left mirroring, skipping ineligible members, and — for `radiogroup` and
`tablist`, where Tab reaches buttons — its single Tab stop; built-in role keys match a
lowercase role written alone.

| Widget | Write | Supplied by | Recipe / notes |
| --- | --- | --- | --- |
| Segmented control | `row role="radiogroup"` of `button role="radio" aria-checked=…` | Tag or role | [Remembered setting](recipes/persisted-setting.md). Platform control where projected; otherwise the kernel `roles` table on the six hosts above. |
| Tabs | `row role="tablist"` of `button role="tab" aria-selected=…` | Tag or role | [Tabs](recipes/tabs.md). Platform control where projected; otherwise the kernel `roles` table on the six hosts above. |
| Menu | `popover="auto" role="menu"` opened by `popovertarget` or `contextPopover` | Tag or role | [List rows](recipes/list-rows.md). Platform menu or menu surface where projected; otherwise the kernel `roles` table on the six hosts above. |
| Single-choice picker | `select` of `option`s | Tag or role | [Grouped form](recipes/grouped-form.md). Built-in control. |
| Date or time picker | `input type="date"`, `"time"`, `"datetime-local"` | Tag or role | [Grouped form](recipes/grouped-form.md). Built-in control. |
| List | `list` (plain or `appearance="auto"`) | Tag or role | [List rows](recipes/list-rows.md), [grouped form](recipes/grouped-form.md). Built-in control. |
| Placed toolbar (iOS/iPadOS `bottom`, macOS `window`) | `row role="toolbar"` with `toolbarPlacement="bottom"` or `"window"` (optional `"navigation"` on Mac window-toolbar buttons) | Tag or role (where projected) | Platform bar on iOS and iPadOS (`bottom`, directly in a route's column) and on macOS (`window`; `contract vocab toolbarPlacement`). Where not projected — off those hosts, and for `toolbarPlacement="keyboard"` on every host — the row stays authored with no built-in keys (though `toolbarPlacement` still suppresses `lower-role-keys`); handle keys as below. |
| Combobox or command palette | `input role="combobox"` (`aria-controls`, `aria-activedescendant`) with `role="listbox"` of `role="option"` (`tabindex=-1`, `retainFocus=true`) | Recipe | [Combobox](recipes/combobox.md). `aria-controls` suppresses `lower-role-keys` when the compiler can match the listbox's `id` statically (a literal `id` it resolves from `aria-controls`, or the same expression on both); `aria-activedescendant` is read only by the web today. On the web, a command palette is the same recipe in a `dialog`: guard its `Escape` branch with `and open and hits.length > 0` so Escape closes open options and the next Escape dismisses the dialog. |
| In-page `toolbar` (and unprojected `toolbarPlacement`), focusable `listbox` (including multi-select), `tree`, `treegrid`, `grid`, in-window `menubar` | Element with that `role` and a `key` action | App `key` action | [A hand-painted group](#a-hand-painted-group). On a literal composite `role` without built-in keys (including another spelling of `radiogroup`, `tablist` or `menu`), the compiler warns with `lower-role-keys` unless the group or a descendant has `key` or `keycapture`, another element's `aria-controls` matches its `id` statically, or a `toolbar` sets `toolbarPlacement` (which silences the warning even where the bar is not projected). Members keep their ordinary focusability: use a focusable control as each cell (such as `button role="gridcell"` in a `grid`). For the macOS menu bar, place buttons with `-exact-menu` rather than `role="menubar"`. |

### A hand-painted group

Put `key=` on the member controls (a wrapper box with `key=` adds a Tab stop on the web
and Linux; [keys](contract-grammar.md#keys)), give each mounted instance a unique `id`
prefix for its member IDs, fallback ID and `focus()` targets, mirror `ArrowLeft` and
`ArrowRight` with the page's writing direction (`exactPage().dir`), track current focus
separately from the remembered stop so unfocused removal does not steal focus, and call
`focus(id)` on a surviving neighbour — or a fallback control outside the group — when the
focused item is removed. That removal `focus(id)` is for groups with no row in the `roles`
table (and for hosts without built-in removal recovery yet): for a painted `radiogroup`,
`tablist` or `menu` on the web, Linux, Windows and Android, the host moves the focus to the next
eligible member, else the nearest preceding one, when a surviving group's focused member is
removed, unless the commit's own `focus(id)`, `blur()` or another surface takes it
(LLP 1166.000 D6). Roving `tabindex` keeps the group to one Tab stop on the web, macOS,
iOS and Android (with a hardware keyboard), Linux and Windows (the terminal walks every
eligible control whatever its `tabindex`, while running arrow movement and removal
recovery). On tvOS, arrow keys do not reach `key=`, so the example keeps every enabled
member at `tabindex=0` when `exactPage().platform` is `"tvos"`:

```contract
shape Page
  dir: string
  platform: string

component App
  view
    Toolbar(prefix="tools")

component Toolbar
  props
    prefix: string
  resource page = exactPage() as shape Page
  state xs = ["Cut", "Off", "Copy", "Pin"]
  state at = "Cut"
  state cur = ""
  derive ok = xs.filter(t => t != "Off")
  derive allStops = page.platform == "tvos"
  action on(x: string)
    at = x
    cur = x
  action off(x: string)
    if cur == x
      cur = ""
  action set(to: option<string>, go: bool)
    let v = match to { case some(x) => x, case none => "" }
    at = v
    if go
      focus(v == "" ? `${prefix}-out` : `${prefix}-${v}`)
  action keys(k: string, e: KeyboardEvent)
    let n = ok.length
    if not (e.isComposing or e.ctrlKey or e.altKey or e.metaKey) and n > 0
      let i = max(ok.indexOf(at), 0)
      let rtl = page.dir == "rtl"
      let fwd = rtl ? "ArrowLeft" : "ArrowRight"
      let back = rtl ? "ArrowRight" : "ArrowLeft"
      let to = k == "Home" ? 0 : k == "End" ? n - 1 : k == fwd ? (i + 1) % n : k == back ? (i + n - 1) % n : -1
      if to >= 0
        preventDefault()
        set(ok.at(to), true)
  action rm(x: string)
    let r = ok.filter(t => t != x)
    let was = cur == x
    if x == at or was
      cur = ""
      set(r.at(min(max(ok.indexOf(x), 0), r.length - 1)), was)
    xs = xs.filter(t => t != x)
  view
    column
      button "Prev" testId=`${prefix}-prev`
      row role="toolbar" aria-label="Tools"
        for t in xs key=t
          button t id=`${prefix}-${t}` testId=`${prefix}-${t}` disabled=(t == "Off") tabindex=(t != "Off" and (allStops or t == at) ? 0 : -1) key=keys focus=on(t) blur=off(t) press=rm(t)
      button "Out" id=`${prefix}-out` testId=`${prefix}-out`
```

```contract-test
test "Tab" on web, linux
  type "tools-prev" key "Tab"
  expect focused "tools-Cut"
  type "tools-Cut" key "ArrowRight"
  expect focused "tools-Copy"
  type "tools-Copy" key "Tab"
  expect focused "tools-out"
  type "tools-out" key "Shift+Tab"
  expect focused "tools-Copy"
  type "tools-prev" key "Tab"
  expect focused "tools-Copy"

test "keys" on web, linux
  type "tools-Cut" key "ArrowRight"
  expect focused "tools-Copy"
  type "tools-Copy" key "Space"
  expect focused "tools-Pin"
  type "tools-Pin" key "Space"
  expect focused "tools-Cut"
  type "tools-Cut" key "Space"
  expect focused "tools-out"

test "all stops on tvos" on web, linux
  prefer platform tvos
  type "tools-prev" key "Tab"
  expect focused "tools-Cut"
  type "tools-Cut" key "Tab"
  expect focused "tools-Copy"
  type "tools-Copy" key "Tab"
  expect focused "tools-Pin"
  type "tools-Pin" key "Tab"
  expect focused "tools-out"
```

### Announcing a change

There is no announce call. A screen reader reads a live region as its text changes: a
`text role="status"` (or `aria-live="polite"`) is polite, asking to wait for current
speech, and a `text role="alert"` (or `aria-live="assertive"`) asks to interrupt it.
`aria-live` wins over the role's, and `aria-live="off"` silences a `status`. To announce
a result, a form's error or "3 selected", keep such a `text` mounted, empty until there is
something to say, and change its text ([recipe](recipes/announce.md)):

- Put the role on the `text` itself. Apple hosts read the text under a live box, but on
  Windows a box is read by its own accessible name, which it takes only from an
  `aria-label`, so a `row role="status"` whose child text changes says nothing there;
  Android sends the change from the box, and what TalkBack reads of it is untested.
- Leave `aria-label` off the region: on Android and Windows it is what is read, and a
  change of the text alone is not.
- Text the region already had is not read again. One that arrives holding its text is read
  on some hosts and not others (below), so mount it first.

| Host | What it does |
| --- | --- |
| iOS, iPadOS, tvOS | `UIAccessibility.post(notification: .announcement)` with the region's text, queued behind current speech when polite. An `alert` that arrives is also announced, except one already there when the app launches. A region under `aria-hidden` says nothing |
| macOS | `NSAccessibility.post(… .announcementRequested)` with the text, at low priority when polite and high when assertive; an arriving `alert` as on iOS. VoiceOver may still finish the focused control's speech first |
| Web | the browser: the element carries its `role` and any `aria-live`, and the screen reader treats it as any page's live region |
| Android | the node is a polite or assertive live region (`AccessibilityNodeInfo.setLiveRegion`), and a content change is sent from it when its accessible name changes and, usually, when it arrives; that is what TalkBack reads a live region by. TalkBack itself has not been heard reading one |
| Windows | AccessKit's UI Automation adapter: the node's `LiveSetting`, and a `LiveRegionChanged` event when its name changes, when it arrives with a name, or when a named node changes to a live priority. Not yet heard from Narrator |
| Linux on Wayland | AccessKit sends an AT-SPI `Object:Announcement` when a live name changes or arrives, with the text and its polite or assertive priority. Orca speaks it. Headless, KMS and VNC have no desktop publisher. |
| watchOS | nothing: the watch entry refuses `aria-live`, and its SwiftUI driver posts no announcement for a `status` or `alert` |

## Sound, MIDI and media

A sound effect is a declared WAV that an action plays (LLP
1096): `sound "assets/…wav"` at the
top level (16-bit or float PCM, one or two channels, at most 10 s; the compiler
reads it), then `playSound(src, at=, gain=, group=, playbackRate=, pan=)` from any
action. A path built at run time (`` `assets/kits/${kit}/kick.wav` ``) plays only the
files a `sound` line declares, so declare each one it can name. Every call is a new
voice, so a retrigger is another call. `at=` is the runner's clock
(`performanceNow()`'s milliseconds; the past means now), `gain=` a linear 0–1, and a
`group=` is monophonic by start time: a voice ends where the next one in its
group starts, as a drum machine's choke does. `playbackRate=` (0.25–4, Web Audio's
name) moves pitch and length together, as tape does: at 2 a voice is an octave up and
lasts half as long. `pan=` places it from −1 (left) to 1 (right) by Web Audio's
equal-power law (LLP 1125
D10). `stopSounds()` (or `stopSounds(group=…)`) ends what
sounds and cancels what waits. `setSounds(group=, gain=, playbackRate=, pan=, ramp=)`
changes what sounds and waits, in the group when one is given, without starting it again:
each value given moves in a straight line from where it is to the new one over `ramp=`
milliseconds (20 if left out, so a value set at every `pointermove` glides; 0 is a step),
and a voice not yet started takes it outright (LLP 1096 D14). A sound that follows a
drag starts with `playSound(…, group="drag")` on `pointerdown` and changes with
`setSounds(group="drag", …)` on each move. A rate change moves the voice's end by
what is left of its file, and a voice that had no `pan=` is panned from then on,
so give one that will pan its starting pan in `playSound` (a mono sound is 3 dB
quieter once panned, even centred). The web plays the first sound after the page's first
tap or key. Android plays through an arm loaded at the first sound, sharing Apple's
mixer. Its `audio_session` defaults to `"ambient"`: mixing, no audio focus, and
silent while the ringer is silent or vibrating. `"playback"` takes focus;
`"playback-mix"` mixes without ducking other audio. Android stops effects in the
background and when headphones are unplugged; the next foreground effects open
the output again. Linux and Windows keep the record and play nothing.

```contract
sound "assets/ding.wav"

component Ding
  action ding
    playSound("assets/ding.wav")
  view
    button "Ding" press=ding
```

To keep time (a metronome, a drum machine, an interval timer, a rhythm game), declare
what should play with a `sequence` and let the runner play it (LLP
1125 D2–D5); do not
start hits from a timer ([a step sequencer](recipes/sequencer.md): lanes of their own
lengths, a kit, pause and resume, MIDI). It has a task's gate, and one `play(tracks,
bpm=…)`. A track loops at its own `beats`, `loops` times or forever (0), so tracks of
different lengths run against each other; a step is at a `beat` (a sixteenth is
`0.25`) and plays a sample, a haptic, or both. The runner issues the steps into
the voice table a second ahead on its own clock, so no action runs per step and a
busy frame does not move a beat. The arguments are read again after every commit:
change the pattern or the tempo in state and it plays from that commit, the tempo
without a jump in phase. `from=-4` with `countIn=` is a count-in; `ended=` runs an
action when a finite take ends, at that time:

```text
shape Step
  beat: number
  src: string
  gain: number
  group: string
  note: number
  velocity: number
  channel: number
  duration: number
  haptic: string

shape Track
  beats: number
  loops: number
  offset: number
  output: string
  steps: Step[]

fn click(beat: number, gain: number): Step = Step(beat=beat, src="assets/click.wav", gain=gain, group="click", note=-1, velocity=100, channel=0, duration=0.1, haptic="")

component Metronome
  state playing = false
  state bpm = 120
  resource transport = exactTransport() as shape Transport
  derive bar = [Track(beats=4, loops=0, offset=0, output="", steps=[click(0, 1), click(1, 0.5), click(2, 0.5), click(3, 0.5)])]
  sequence beat when playing
    play(bar, bpm=bpm, from=-4, countIn=[click(0, 1), click(1, 1), click(2, 1), click(3, 1)])
```

The shapes are flat and positional, as `playSounds`'s hit is: "none" is `""` or
`-1`. Keep the tracks in a `derive`, so a commit that changes nothing else
compares them at once. `exactTransport()` says what plays (`state`, `reason`,
`bpm`, `anchorAt`, `anchorBeat`); the beat now is `anchorBeat + (performanceNow() -
anchorAt) * bpm / 60000`. A playhead or beat light follows it as an animation, not a
frame task: a loop whose opacity is a computed `linear()` curve on a clock timeline,
re-read by a task keyed on the anchor ("Following the transport", below), so no app
code runs while it plays. A frame task is for text that changes
with the beat, gated on it being shown, whose action writes the beat, not the time, so a
frame that moves no beat commits nothing. The gate turning
false stops it; `stopSounds()` silences what sounds and the next steps still play.
For one or two scheduled hits, `playSounds(hits)` with `at=` is enough (a list of a
shape whose fields are, in order, `src`, `at`, `gain` and `group`, then optionally
`playbackRate` and then `pan`).

**Following the transport.** A playhead or a beat light that follows `exactTransport()`
is an animation, not a frame task: each light loops over its cycle (a bar, a lane) and
Core Animation or the browser plays it, so no app code runs while the music plays.
`level` passes a `linear()` curve's output through as the opacity, so a computed curve
says when in the cycle the light is lit; a negative delay puts the cycle where the
transport is; a clock timeline keeps a light mounted later in the same phase.

```contract
timeline Transport
keyframes level
  from opacity=0
  to opacity=1

shape Transport
  state: string
  reason: string
  bpm: number
  anchorAt: number
  anchorBeat: number

shape Step
  beat: number
  src: string
  gain: number
  group: string
  note: number
  velocity: number
  channel: number
  duration: number
  haptic: string

shape Track
  beats: number
  loops: number
  offset: number
  output: string
  steps: Step[]

fn pct(t: number, cycle: number): string = `${round(t / cycle * 10000) / 100}%`
// Lit through the first `span` ms of each `cycle`, a cycle starting `start` ms along the
// beat grid; `pos` is where the transport was when the loop mounted.
fn lit(span: number, cycle: number, start: number, pos: number): string = `level ${cycle}ms linear(1 0% ${pct(span, cycle)}, 0 ${pct(span, cycle)} 100%) ${0 - (((pos - start) % cycle) + cycle) % cycle}ms infinite`

component Beats
  state playing = false
  state pos = 0
  state synced = ""
  resource transport = exactTransport() as shape Transport
  derive anchor = `${transport.anchorAt} ${transport.anchorBeat} ${transport.bpm}`
  // `transport.bpm` is 0 before anything has played; a derive may not be Infinity.
  derive beat = 60000 / max(1, transport.bpm)
  sequence click when playing
    play([Track(beats=1, loops=0, offset=0, output="", steps=[])], bpm=120)
  // Where the transport is, read once per play, seek or tempo change.
  task follow when transport.state == "playing" key=anchor
    after(1, sync)
  action sync
    pos = transport.anchorBeat * beat + performanceNow() - transport.anchorAt
    synced = anchor
  action toggle
    playing = not playing
  view
    column padding=16 gap=8
      button press=toggle testId="toggle"
        text (playing ? "Stop" : "Play")
      row gap=8 role="img" aria-label="Beat"
        for i in range(4) key=i
          view flex=1 padding=4 border-radius=4 position="relative" background-color="-exact-tertiary-fill"
            if transport.state == "playing" and synced == anchor
              for g in [synced] key=g
                view position="absolute" inset=0 border-radius=4 background-color="AccentColor" opacity=0
                  animation=lit(beat, 4 * beat, i * beat, pos) animation-timeline=Transport
```

- **What stays a frame task:** text that changes with the beat ("Count-in 3"), gated on the
  transport states that show it. Its action writes the beat, `floor(anchorBeat +
  (performanceNow() - anchorAt) * bpm / 60000)`, never the time: the runner compares state
  after an action, so a frame on which the beat has not changed commits nothing and draws
  nothing (`apps/metronome/app.contract`'s `readout`). Read the position in an action (a
  pause's) as `anchorBeat + (performanceNow() - anchorAt) * bpm / 60000` beats.
- **A light that is not just on or off** puts every stop in the curve. Over a four-step cycle,
  a trail ember lit the step after the head and fading from 0.4 to 0.18 through it is
  `linear(0 0% 25%, 0.4 25%, 0.18 50%, 0 50% 100%)`; a fade after the beat is a few stops
  sampled from its easing.
- **A one-off change at a beat** (dim two beats after a touch) is a finite animation whose delay
  is that beat's distance from now; a second, identical `keyframes` name restarts it, as CSS
  restarts an animation only when its name changes.

Tests read the runner's record: `expect sound has "assets/ding.wav" at 0`, with any
of `gain`, `ends`, `playbackRate`, `pan` and `by end|group|cut|stop|cancelled|edit`, or
`expect sound missing …`; a sequence's steps are voices like any other, so `clock
+2000` then `expect sound has "assets/click.wav" at 1500` works with no audio, and
`expect state transport.state == "playing"` reads the transport.
`state sounds` lists the last 64 voices, `state transport` the transport.

MIDI is Web MIDI's, and the runner keeps its queue as it keeps the voices (LLP
1125 D6–D8). Grant `device.midi purpose.midi`, a line of the data module's grants
(`export const grants` in `app.ts`, `grants()` in Rust) whose second word is a key of
`strings/en.json`: `"purpose.midi": "…"`, the text the person is shown when asked. Read the ports with `resource midi = exactMIDI() as
shape MIDI` (`state`: `prompt`, `granted`, `denied`, `unavailable`; `outputs` and
`inputs`, each `{id, name, manufacturer, state}`; `sent`, the last 128 messages that
went out in time order, each `{output, data, timeStamp}`, Timing Clock left out: an activity log; a track whose `output` is `""`, and `sendMIDI("", …)`, go to no device but are listed with `output: ""`, so the log shows what plays with none connected), ask for them from a press with
`requestMIDIAccess()`, and let the person pick an output (a `select` of
`midi.outputs` by `id`). Then a step's `note` plays on its track's `output` (a
note-on, and a note-off `duration` beats later), `clockOut=output` on `play`
sends clock, Start and Stop, and `sendMIDI(output, [144, 60, 100], at=…)` sends
whole messages from an action. Hear a controller with `midimessage=heard
midiinputs=[id]` (the action may take a `MIDIMessageEvent`: `input`, `data`,
`timeStamp`, `beat`). To keep a device's time instead, `clock=input` on `play`
(a `select` of `midi.inputs`): it waits (`transport.state == "waiting"`) until the
device sends Start, then plays at the device's tempo (`transport.bpm`), and its
Stop leaves it waiting again. Nothing to schedule by hand: a host hands each message to the
device 50 ms before it is due, so an edit or a stop takes back what has not gone.
Test it with no device: `prefer midi.outputs "OP-XY"` then `tap "connect"`, and
`expect midi sent "OP-XY" 99 4c 7f at 0` (bytes in hex) or `expect midi missing …`;
`tap midi "keys" 90 3c 64` is a message from an input, `tap midi "keys" clock 125
1000` a second of its clock at 125 bpm; `state midi` lists the
queue ([Metronome](../apps/metronome/app.contract) is whole).

A video is HTML's `video`, not a native view (LLP 1042):
`video "assets/intro.mp4" poster="assets/intro.jpg" autoplay=true muted=true loop=true
playsinline=true object-fit="cover"` is a looping hero, which Apple draws with an
`AVPlayerLayer`. With `loop`, Apple starts over with no gap, and each loop
reports `seeking`, `seeked` and `timeupdate`, as HTML's looping seek does. Give it a `poster` (a still of its first frame): AVPlayer takes 50 ms
to a second to draw its first frame after launch, and the poster shows until it has.
On macOS and iOS, when `poster` changes and `src` stays the same, the old poster stays visible until the new image loads or fails to. Removing `poster` clears it at once.
Its box is a replaced element's: with `width` and `height` auto it is the source's
natural size (300×150 until the metadata arrives), even when it is absolutely
positioned with `inset=0`, since opposing insets do not stretch a replaced element
(CSS 2.1 §10.3.8, §10.6.5), and an adaptive stream's box changes with each
rendition. To fill a box, write `width="100%" height="100%"` with `object-fit`.

On Apple, the player normally caps HLS renditions to the video's box.
`preferredMaximumResolution="640x360"` sets an author bound below that.
`startsOnFirstEligibleVariant=true` starts from the first eligible variant in
playlist order, bounded by what the box needs and the author bound; a playlist
without rendition sizes uses AVFoundation's normal selection. Playlist order
plus this flag is the start control; Exact does not reorder variants or offer
a `start-quality` attribute. See Apple's
[`startsOnFirstEligibleVariant`](https://developer.apple.com/documentation/avfoundation/avplayeritem/startsonfirsteligiblevariant).

For custom loading on Apple, mark the video `hatch="clip"` and declare that
element hatch for `ios` and `macos` in `app.json`. The app's Swift in
`modules/apple/` receives `elementConfiguration(_:_:)` synchronously before
each item is made, including source changes and `load(id)`, in list rows too.
The configuration is an `NSMutableDictionary`: `url` is the resolved source
`URL`; set `asset` to an `AVURLAsset` with your options or resource loader.
Leaving `asset` unset keeps normal loading. A cold launch waits for hatch
registration. The supplied asset goes through the same rendition bounds and
start preference. Do not load its tracks to warm it: that can select a rendition
before the item exists. At `built`, or `changed` if the player was deferred,
`element.platform` is the `AVPlayer`. Exact owns its item, playback and authored
preferences; configure loading here and add observations afterward.

For example, an app that implements a `PlaylistLoader` delegate can fetch a
multivariant playlist, put its chosen start first, make the remaining URIs
absolute, and serve it under its own scheme:

```swift
import AVFoundation

// In the app's ExactModule subclass; PlaylistLoader is the app's delegate.
private var loaders: [ObjectIdentifier: PlaylistLoader] = [:]

override func elementConfiguration(_ element: ExactElement, _ configuration: AnyObject) {
    guard element.hatch == .clip, let config = configuration as? NSMutableDictionary,
          let source = config["url"] as? URL else { return }
    let loader = PlaylistLoader(source: source)
    let asset = AVURLAsset(url: loader.url)
    asset.resourceLoader.setDelegate(loader, queue: loader.queue)
    loaders[ObjectIdentifier(element)] = loader
    config["asset"] = asset
}

override func elementEnded(_ element: ExactElement) {
    loaders.removeValue(forKey: ObjectIdentifier(element))
}
```

Keep the delegate alive while its asset is in use: the resource loader holds it
[weakly](https://developer.apple.com/documentation/avfoundation/avassetresourceloader/delegate).
A private scheme changes AirPlay and FairPlay loading behaviour; the app must
test those paths with its loader. This video hook is Apple only. Android has no
video player hook yet; the web uses its own media element.

`audio` stays HTML's player for long media
(a song, a podcast: `video`'s props and events with no picture, LLP 1042 §8).

A media source is the string an `image` takes, `app:/data` files included: an
episode the data module downloaded with `storage.fs` plays on every host but
headless Linux, which has no player. An empty `src` fails (`error`
`src-not-supported`), as HTML's does, so render the element once it has a
source. On Apple, a bundled or `app:/` HLS playlist fails with
`src-not-supported`; use a bundled MP4 or serve the HLS playlist over HTTP(S).
On Android a `video` plays an `http(s)` source as a URL and an `app:/` source from
the app's files. A source with no scheme is a file the app ships, its leading slashes
dropped. A path that names no shipped file or leads outside them (through `..` or a
symbolic link), and any other scheme, fail with `src-not-supported`.
A bound `currentTime` seeks when its value changes; to seek to the same
time again (a skip back, "start over", a scrubber let go where it was grabbed)
call `fastSeek(id, seconds)`, which seeks each time it runs. `load(id)` loads the
source again: a retry after an `error`, or a file written since. Both name the
element by its `id`, as `focus` does.

For a URL-backed `video`, gate a custom PiP button on the bool field
`pictureInPictureEnabled` of an `exactPage()` resource. Its press calls
`requestPictureInPicture("clip")`. Bind `enterpictureinpicture` and
`leavepictureinpicture` on the video to reflect the actual presentation,
including a change from the player's own controls. A refused request fires
`pictureinpictureerror(reason)`. The browser needs transient user activation.
A task or a reply can start PiP only while that activation still holds.
`exitPictureInPicture()` closes the floating video. The image options below
apply only to images. [Host support](reference.md#video-picture-in-picture)

Pictures that are not a video (a page a server streams as JPEG frames, a
camera's stills) float in the platform's picture-in-picture window with
`requestPictureInPicture("id")` on the `image` that shows them: the window
shows each picture its `src` names next, and the image hears
`enterpictureinpicture` and `leavepictureinpicture`;
`exitPictureInPicture()` closes the window. A request that fails is the
image's `pictureinpictureerror(message)`, on every host that cannot float it
too, so handle it where a press asked: a toast, the control unpressed. The
image may be a hidden 1-point one that a stream of its own paints; removing it
closes the window. macOS and the web's JS target float it
(LLP 1042 §9). Leave the window to the platform
unless the app must look like another: `presentation="window"` asks for a
browser's picture-in-picture window as Chromium draws it on the Mac, and
`presentation="panel"` for a floating panel with a title bar, each with
`title=`, `width=` and `height=` (LLP 1042 §9.1); the web shows either in
Document Picture-in-Picture's window where the browser has one. On macOS
each image asked for in a panel gets a panel of its own, while the
picture-in-picture window (the platform's or `"window"`) holds one image
at a time, as a browser's does, and moves to the next that asks
(LLP 1042 §9.2).

To be the system's Now Playing app (the media keys, the lock screen, Control
Center, a headset's buttons, the browser's media hub), give the player the Media
Session's `metadata=MediaMetadata(…)` and bind its actions as the element's events
(LLP 1098):

```contract
component Episode
  state paused = true
  state seek = 0
  state at = 0
  state part = 1
  action ticked(t: number)
    at = t
  action skipBy(sign: number, d: MediaSessionActionDetails)
    seek = max(0, at + sign * d.seekOffset)
  action seekAt(d: MediaSessionActionDetails)
    seek = d.seekTime
  action restart
    seek = 0
  action nextPart
    part = part + 1
  action hostPaused
    paused = true
  action hostPlaying
    paused = false
  view
    audio "assets/episode.mp3" paused=paused currentTime=seek timeupdate=ticked
      metadata=MediaMetadata(title=`Episode 12, part ${part}`, artist="The Show", album="", artwork="assets/art.png")
      seekbackwardOffset=15 seekforwardOffset=30
      seekbackward=skipBy(-1) seekforward=skipBy(1) seekto=seekAt
      previoustrack=restart nexttrack=nextPart
      pause=hostPaused playing=hostPlaying
```

- Every field is named (`album=""` when there is none); `artwork` is one image,
  an `https:` URL or an app asset path.
- The six actions are `setActionHandler`'s names: `seekbackward`, `seekforward`,
  `seekto`, `previoustrack`, `nexttrack`, `stop`. Each offers a last
  `MediaSessionActionDetails` (`action`, `seekOffset`, `seekTime`, `fastSeek`) to
  take or leave. A bound action is an offered control; the lock screen shows no
  skip button for an app that does not bind one.
- `seekbackwardOffset`/`seekforwardOffset` are what the lock screen shows and
  the `seekOffset` when the platform gives none (default 10). Keep an action that
  ignores the record (`seekforward=skip(30)`) at the offset it declares.
- Play and pause are the element's own: the platform plays and pauses the player
  and the app hears `play`, `playing` and `pause`. With `paused` bound, mirror
  them, as above.
- A Mac's previous and next keys send `previoustrack` and `nexttrack`, not the
  seeks: bind both.
- One element owns the session: the claimant that most recently started playing,
  kept while it is paused.
- On iOS the build refuses a claimant without `"audio_session": "playback"` and
  `"audio"` in `host.ios.backgroundModes` in `app.json`. `"playback-mix"` does
  not qualify: a mixable session is never Now Playing.

Tests trigger an action as the platform would and read what is published:
`tap "audio" mediasession "seekto" 600` (the seconds are a seek's `seekOffset`,
`seekto`'s time), `expect mediasession title == "Episode 12, part 1"`, `expect
mediasession has "nexttrack"`; `state mediaSession` is the whole record.

### Markdown editing and colour

A Markdown editor is a `textarea` with `markup="markdown"`; a `text` with it is
the reader (one node; the value stays the source string). Its toolbar uses
`retainFocus=true` (on each button, or once on an ancestor container) calling
`format(id, command[, argument])`, and its
`select` event hands an action the formats at the selection, for active states
([Markdown](contract-grammar.md#markdown-markup-format-select): the commands and
the `MarkdownSelection` fields):

```contract
component Editor
  state body = "# Title"
  state bold = false
  action edit(v: string)
    body = v
  action selected(s: MarkdownSelection)
    bold = ` ${s.formats} `.includes(" bold ")
  action embolden
    format("editor", "bold")
  view
    column
      button (bold ? "Bold (on)" : "Bold") press=embolden retainFocus=true
      textarea id="editor" value=body input=edit select=selected markup="markdown"
      text body markup="markdown"
```

A document longer than a screen is one reader per block, never one reader for
the whole document ([long text](recipes/long-text.md)).

Mentions, tags and citations drawn as pills in that editor and reader are
inline atoms: declare `atom` kinds by their source form, list them in `atoms=`,
give each source a face with `atomFaces=` (its label, icon and tooltip, its
colours when one chip is not coloured as its kind is, and its direction when a
chip must read left to right in right-to-left text, `direction="ltr"`, and its
accessible name when the drawn label is not what a screen reader should say,
`ariaLabel=`), add `role="none"` on an `atom` that only shows (read once inline
with no button stop and no `atompress`, while a press still selects it), and hear
`atompress=`
([inline atoms](contract-grammar.md#inline-atoms-atom-atoms-atomfaces-atompress)).
On the web and Apple hosts (macOS, iOS, tvOS) a `text` or `textarea` without
`markup="markdown"` (or with `markup="none"`) draws the same pills in literal
text. watchOS, Linux, Windows, Android and the terminal refuse `atoms` without
`markup="markdown"` at build or boot.
Unsaid, a pill is the platform's token; when the design draws its chips another
way, write that on the `atom` as CSS (`padding-inline`, `border`,
`border-radius`, an icon's size and the gap after it with `-exact-icon-size` and
`gap`, a ring in a `:checked` block, an underline in a `:hover` block) and leave
the rest to the platform.
Keep them out of your own rules over `setSelectionRange` and `beforeinput`: the
editor keeps a caret out of an atom and deletes it whole. An editor where
Arabic or Hebrew lines sit beside English ones gives each line its base
direction with `paragraphDirs`, HTML's `dir` words, one per source line
([Markdown](contract-grammar.md#markdown-markup-format-select)).

Choose a colour by what it means, not by how it looks. **The accent is for
what the user can act on**: a link, a plain button's title or symbol, a filled
button's fill, a toggle's on state, the icon of a tappable row. Write it as
`AccentColor`, never as the colour the accent happens to be today
(`-exact-system-blue`): the platform keeps the accent dynamic and dims it to
grey behind an alert or a sheet to say the screen under it is inert. **A
colour of its own is for what means something by itself**: status
(`-exact-system-green`, `-exact-system-red`), text hierarchy (`-exact-label`,
`-exact-secondary-label`), data, and marks. A colour of its own never dims,
except on a native button, which greys whole as UIKit greys a button, its
symbol's `-exact-tint-color` too. On iOS the tint dims, whoever set it (the
root's `accent-color` or a node's own), as UIKit greys a view's `tintColor`:
controls, bars, text, symbols, fills, shadows, gradient stops and SVG paints in `AccentColor`.
To keep the tint from dimming on a mark that must follow an accent the app
cannot write as a value (a theme's, or one the person picks), write
`-exact-tint-adjustment="normal"` on it or an ancestor (UIKit's
`tintAdjustmentMode`). On a standard list row write it on the `row`, whose cell
UIKit draws the image in; on the image it does nothing. A bar, its items and a
tab bar keep the mode of the views UIKit holds them in, so they grey with the
screen whatever their nodes say.
Set the app's accent once, on the root:
`accent-color` on the root element is the app's accent, and on iOS it is the
window's tint, as an AccentColor asset is, so every `AccentColor`, bar, sheet
and alert follows it. On Apple hosts only, an app may instead ship its accent
as an `AccentColor` colour set in its asset catalog
(`modules/apple/*.xcassets`, below): the build names it in the app's
Info.plist (`NSAccentColorName`, as Xcode does), and it is the accent wherever
the root's `accent-color` is `auto` or absent (UIKit applies it as every
view's tint; macOS's AppKit uses it where the user's system accent is
Multicolour). The web, Linux and Windows never read it: there the root's
`accent-color` is the accent the controls take, and the web's `AccentColor`
keyword stays the browser's, so an app that wants one accent everywhere writes
it on the root. On Android a design's `AccentColor` (an `app.forma` theme) is
the controls' accent too, and it seeds Material's whole scheme in place of the
device's wallpaper palette (LLP 1115.001 D4); a root `accent-color` only tints.

Keep `id` and `testId` separate:

- `id`: host command target, geometry, cross-node references.
- `testId`: driver/test target and platform automation identifier. On the web it
  is `data-testid`, not the DOM `id` (a brief that asks for element ids wants
  `id=`, and `testId=` too where tests target the node); on Apple hosts
  (iOS, macOS, tvOS) it is `accessibilityIdentifier` (XCUITest and Maestro);
  on Android it is `AccessibilityNodeInfo.viewIdResourceName` formatted as
  `<package>:id/<testId>`, matching a native view with `android:id`
  (UI Automator's `By.res(package, testId)` and Maestro's `id:`); in a Linux
  desktop window it is AT-SPI's `AccessibleId` and on Windows UI Automation's
  `AutomationId`; on the terminal host it is a driver target only.
- `for` key: data identity for row lifetime, not either node id.

Events bind actions (`press=save`, `input=edit(item.id)`). Captured arguments come
before host payload arguments. Do not add an event object or a JavaScript closure.
`navigate` is special: no captured arguments and zero or one location parameter.
`transformgeometry` and `transformrelease` must be paired on a 2-axis target; a
1-axis target (`transformDragAxis="x"` or `"y"`, optionally with
`transformDragBounds="<min> <max>"` in CSS `<length-percentage>` resolved against the
target's own axis dimension) may omit `transformgeometry`, locks the perpendicular
axis and scale, clamps live drag and spring return, and yields perpendicular pans
and pinch (LLP 1057.001 §4). The complete payload
matrix is in [events](contract-grammar.md#events).

Known host commands are statements, not expression-returning functions. Several
commands have specialized argument checks; some generic commands leave validation
to the host. Do not infer that compiler acceptance proves a command's arguments
work. Use the command's working fixture and inspect its host result.

`relaunch()` restarts the standalone macOS process after its orderly quit,
including the storage drain; it works with the development menu off. A
`beforeunload` cancellation cancels the restart. The web reloads the page.
iOS/tvOS, Linux and native agent sessions journal a refusal; for a scripted
restart, start another drive on the same `--storage`. See [host commands](contract-grammar.md#host-commands).

### Bar buttons, glass and the search field

- iOS 26 puts adjacent ungrouped bar buttons on one glass capsule. `buttonStyle="glass"`
  on each gives it a separate capsule of its own; a `row role="group"` keeps some on one.
- A `popovertarget` button is the item's pull-down menu. Write the menu beside the header;
  one written in it is still its button's menu, never more bar buttons.
- Where UIKit sets the header's `input type="search"` under the title, it hides when
  scrolling while it is empty, as UIKit's does; `position="sticky" top=0` on it keeps the
  search field visible. In a bar (a single stack's bottom bar from iOS 26) it stays.
- The search's close button (iOS's ✕ beside an open search) empties the field, as UIKit's
  does, and the field hears `input` with `""`. It fires `cancel` at the field first, HTML's
  event for a close the person asks for: an action that calls `preventDefault()` there keeps
  the text, so the closed bar still holds it and opening the search again shows it
  (`input type="search" value=query input=search cancel=keepQuery` with `action keepQuery`
  calling `preventDefault()`).
- In an iOS split list, give the header's search input an `aria-controls` that names one
  direct body child of its route. Use a unique ID for each visit. The child holds the
  results in the same route, and its authored visibility determines when UIKit shows its
  results controller over the ordinary list; add `searchResultsPlacement="detail"` to show
  them in the detail column while the split is expanded. An auto-sized results root fills
  UIKit's viewport, so a `flex=1 min-height=0` list inside its flex column scrolls there.
  An authored result link can `open` a detail directly from the list visit. On web and
  macOS the results child stays in the authored layout. See LLP 1127.000.
- A header's buttons that press, and its disabled ones (dimmed, as UIKit's), are bar
  items. A readout (`role="status"`) is the only item drawn as written. An unsupported
  element outside the heading's box fails the build of an app that ships iOS
  (`lower-header-item`). Inside that box, what the title does not show is hidden on iOS
  (`lower-header-unplaced`). A symbol image with no background of its own beside the
  heading in a flex row whose
  other shown children are bar items or symbol images is the title's: iOS draws it
  before or after the title's text, and no warning names it. A symbol in a column,
  a picture, or a symbol beside a text the title does not take is still named.

### A horizontal strip in a sheet

`scrollIntoView(id)` scrolls every scroller above the element, as the web's does, so
scrolling a strip of choices to one moves the sheet's form too. `block="nearest"` leaves a
scroller that already shows it alone and `inline` places it across the strip:
``scrollIntoView(`icon-${i}`, block="nearest", inline="start", behavior="instant")``.

## Native views: touch input

On Android, a hosted module's `View` receives `dispatchTouchEvent` in its own
coordinates. Returning `true` for `ACTION_DOWN` accepts delivery. A drag past
touch slop on an enclosing scroller's axis cancels that delivery and scrolls the
page, as with a button inside an
[Android ViewGroup](https://developer.android.com/develop/ui/views/touch-and-input/gestures/viewgroup).
A view or descendant that needs its own pan calls
`parent.requestDisallowInterceptTouchEvent(true)` before the crossing move;
request it on down to reserve the pan, as the maps package does. Passing `false`
allows interception again. The request clears on up or cancel. After a permitted
crossing on an axis with no scroller, the view keeps hearing moves and the
perpendicular axis can still choose an owner. The view receives the samples
that precede interception in a batched move. A second pointer before
interception stays with the hosted view.
A `modal` route's sheet takes an up-and-down drag the same way: the view keeps
it only if it made the request before the crossing move, so a map in a sheet
pans every way and a button there lets the sheet be dragged by it.
A control that needs one drag axis while leaving the other to enclosing
scrollers (such as a horizontal scrubber inside a `scroll overflow-x="hidden"`
under an authored drawer `pan`) instead overrides `NativeModule.dragAxes(view)`
(`ExactExtension.dragAxes(view)` for package views) to return
`NativeModule.DRAG_HORIZONTAL` or `NativeModule.DRAG_VERTICAL` without calling
`requestDisallowInterceptTouchEvent` on down. The declared axis beats an
ancestor `pan`, same-axis scrollers and sheets once movement passes touch slop,
while exclusive Exact gestures (`swipe`, `transform`, `height`, `group`/`lift`
or a `pan` on the hosted element itself) still win.
See the [Android module seam](../host/android/README.md).

### Native views: accessibility

A native view ([recipe](recipes/native-views.md)) that says nothing to VoiceOver is one
element under its box's `aria-label`, with the traits of its `role`: `button`, `link`,
`img`, `switch` or `checkbox` (`aria-checked`), or `slider` (`aria-valuenow`). A view with
parts sets `accessibilityElements` (`UIAccessibilityElement`s with a label, `.button` and
`accessibilityActivate`); the box is then a group under the label.

### Native views: a package's

A package serves a tag by declaring it in its `exact.json` `views` (LLP 1133.001 D1): an
app that depends on the package places it with no `app.json` entry. Its implementation
makes it in each session, the same instance that answers its names: Swift
`view(_:id:props:events:)` on the `ExactPackage` class, a `roster` of view classes from the
web implementation, Kotlin `ExactExtension.view`; `id` is the node's. On iOS and tvOS a
Swift view that is a view controller's view returns that controller as `controller`: the
host makes it a child of the controller its node shows in (a route's) once that
controller exists, and moves it when the node shows in another (a dialog's sheet), as
for an app's `ExactNativeScreen`. The package adds it to no parent itself. A view
declared `"displayed": true` is told `displayed(id, shown, origin)` when it shows or
hides, and a prop marked `"binds": true` `bound(id, prop, origin)` when it changes. Each report carries
the origin of the commit that changed it. On Apple, a track view attaches its presentation through
`context.tracks.present`. The first matching prop and committed binding subscribe under
the less privileged of the display and binding origins. A replacement native view reads
the held reader and its waveform history when the presentation registers. A track prop
declares `"type": "handle<track>"` and `"binds": true`. For a development
`EXACT_MODULES` override, rebuild the host and its module together.
Hiding, removing or rebinding the runner node
releases its reader. A commit can hand a running track directly to another node.
Props and events must be declared;
an undeclared attribute is `lower-native-attr`. Standard box attributes and the nine
common module events remain available without a declaration. A declared prop may take
a known non-layout attribute's name where it means what CSS means by it (`exact-camera`'s
`object-fit`): written on the tag it goes to the view. A declaration that names a
layout attribute (`width`, `padding`, `flex`) is refused with `bake-view-prop-layout`,
naming the package, view and prop; give the view prop another name. A class's rows
style only the box: `object-fit` in a class never configures the viewfinder, so write
it on `exact-camera` for that. A renamed spelling (`fontSize`) is refused whatever is
declared. `packages/fixtures/swatch` is a whole one.

A view placed by a Contract library counts too, including through a re-export. The app
still declares the view's package as a direct dependency. A component the app never
instantiates does not link its views' implementations.

### A package's GPU surfaces

Pass a design colour to a GPU surface with `canvas surface=board(color("surface.board"))`.
The name must be a literal naming a colour token. Put a CSS colour or a `light-dark()` pair
in the token definition. The argument resolves at the canvas, including its inherited
`color-scheme` and Forma mode pins. A change in the resolved inputs binds them together
and requests a frame, even if only an ancestor's pin changed. In the module,
`ColorTarget::fragment` gives the shader output and `ColorTarget::clear` the
render-pass clear. The [GPU module reference](reference.md#gpu-device-requirements)
describes target precision and Apple system colours. An ordinary string
argument passes its text to the module.

To show a static glTF model, add `@exact/model-viewer` from
`packages/model-viewer` in this checkout. Its `modelViewer` surface supplies
the camera, picking, node styles, faded-behind rendering, clipping and
hotspot labels as Exact children. See [the model viewer recipe](recipes/model-viewer.md)
for a runnable example, file sources and the surface record (LLP 1133.039).

Any package may declare `gpu` beside `views` in its main `exact.json` (LLP 1153.003 D5):

```json
"gpu": {
  "crate": "rust",
  "exactGpu": "0.4",
  "surfaces": { "sky": { "arity": 1, "factory": "sky_surface::surface" } },
  "targets": ["web", "macos", "ios", "linux"]
}
```

`crate` names a directory inside the package containing a standalone `Cargo.toml` and
`Cargo.lock`. Its dependency is `exact-gpu = "0.4"`, without a path or Git source. It uses
`exact_gpu::wgpu` and depends on no other Exact crate. Each factory returns
`Box<dyn exact_gpu::Surface>`. The build generates the registry and `module!` exports,
including the web dependencies; the package writes neither. `packages/fixtures/sky` is
a complete example.

For compute or larger resources, `gpu.limits` and `gpu.features` each take `required`
and `optional` members. Limits are objects of WebGPU camelCase names to nonnegative
integers; features are arrays of WebGPU feature names. For example,
`"limits":{"required":{"maxStorageBufferBindingSize":268435456},"optional":{"maxBufferSize":1073741824}}`
and `"features":{"optional":["float32-filterable","subgroups"]}`. The build checks names,
ranges and duplicate declarations. Each package's device requests its own requirements,
clamping optional entries to the adapter and raising paired limits as needed. An unavailable required entry refuses only that package's surfaces with a
diagnostic; apps that declare nothing keep the existing grant. `Surface::device_ready`
receives the granted `wgpu::Features` and `wgpu::Limits` before preparation, including after
recovery. See [the GPU recipe](recipes/gpu-module.md) for the request and fixture APIs.

The app adds the package with `bun exact.mjs add <directory or @scope/name>` and writes
`canvas surface=sky(false)`. The package's full name supplies the module name:
`@fixture/sky` becomes `fixture-sky`. Duplicate module or surface names are refused,
including conflicts with `gpu.modules`. A placed surface may take up to `arity` positional
arguments; the surface checks named arguments and defaults.

A game's GPU product carries the names of its canvas's arguments (the fields of its
`Options`). The bake refuses a `canvas` that passes a named argument the product does
not declare, or more values by position than it has arguments. The message names the
surface, the argument and the product, and ends with `build again`. It means an edit to
the game's source landed after the GPU product compiled, so build again. The web build
checks its wasm product the same way.

A surface may add `"wgsl": "src"` to name the argument carrying an app shader
(LLP 1181 D9). A string literal there must name a file under `assets/`. The compiler
validates it as plain WGSL without optional WebGPU features, with one fragment
entry, built-in inputs only, one `@location(0) vec4f` output and at most one
resource: a uniform struct at group 0, binding 0. Members may be `f32`, `i32`,
`u32` or `vec2f`–`vec4f`, without aliases,
`@align` or `@size`. `time` and `devicePixelRatio` must be `f32`; `resolution` must
be `vec2f`. `src`, `maxFps`, `animationPlayState`, `alphaMode`, `renderScale` and `playbackRate`
are reserved surface arguments, and the compiler refuses a literal value of the last five that
the surface would refuse. `alphaMode` is `"opaque"` (the default) or `"premultiplied"`, whose fragment returns
colour already multiplied by alpha. `renderScale` is a number above 0 and at most 1 (the
default): the picture is drawn at that fraction of the canvas's device pixels each way and
stretched to the canvas, and `resolution` is the drawn picture's size. The uniform
`devicePixelRatio` is the drawn picture's pixels per CSS pixel, which is the display's ratio
at scale 1. `exactCanvasPerformance` calls that number `effectivePixelRatio`, and its
`devicePixelRatio` is the display's. A shader that needs the display's ratio binds a member
of its own from `exactViewport().devicePixelRatio`. `playbackRate` is a number of at least
0, and 1 when unsaid or `none`: the seconds `time` gains in each second the shader runs. A
changed rate continues from the `time` the shader has reached, so the picture does not
jump, where a uniform the shader multiplies by `time` moves the whole picture when it
changes. At 0 `time` holds. Outside the agent's clock a browser applies a changed rate from
the last frame it drew, which under `maxFps` or after the page was hidden is earlier than
the change, and a rate raised from 0 at the next frame it draws. A uniform member cannot be
named `playbackRate`.
Other named arguments bind members, with a CSS colour accepted for a `vec4f`.
The compiler checks literal values and compares the uniform reader's layout with
naga. Failures report `analyze-surface-shader` at the shader declaration or canvas,
with file, line and column. Computed sources and values are checked when they bind;
surfaces without `wgsl` keep their own validation.

`targets` names hosts among `web`, `macos`, `ios`, `tvos`, `android`, `linux` and
`windows`, and defaults to all of them; the watch draws no GPU surface. An omitted host
builds no artifact for the package, and its canvases there are drawn as they would be
without it: by the app's own `gpu/` module when that registers the name, else by the data
source on Canvas 2D. With neither, the canvas shows only its own styles, and a native host
logs that the module is absent.

Each package resolves in its own generated workspace under `.exact/package-gpu/`.
The checkout supplies `exact-gpu`. The build tries three whole dependency graphs in order:
a merge that prefers newer compatible shared versions while preserving the generated
manifest's exact pins; every package-lock entry except `exact-gpu` and competing exact
pins, plus the checkout's `exact-gpu` and the pinned dependencies; then a merge that
prefers the SDK's versions. The package-first attempt retains multiple versions in one
semver series and adds none of the SDK's other dependency blocks. Cargo resolves each
attempt; a crate Cargo picks that neither lock holds is replaced by the newest version of
the same name and series that one does, if Cargo accepts it. The first attempt whose
versions and checksums all occur in either input lock wins.
Missing Cargo sources are fetched before the locked build. If every attempt fails, the
error names each attempt's failure. An incompatible `exactGpu` requirement stops the
build before resolution. Neither input lock changes.
The app commits no Rust files for a package. Modules load only when their surfaces mount;
package WGSL is compiled into the crate, rather than shipped through `gpu.shaderRoots`.

### Model viewer

`cameraOrbit` is azimuth, polar angle from the top, then radius. Angles take
`deg` or `rad`; lengths take `m`, `cm` or `mm`. A radius of `100%` fits a
sphere around the target; `105%` leaves a margin. Unsaid, the orbit is
`"0deg 75deg 105%"`, `cameraTarget="auto auto auto"` centres the model, and
`fieldOfView="auto"` frames at 30°. A narrow canvas widens the vertical
field of view to keep the model in frame. Zoom changes radius.

Changing the orbit, target or field of view animates to that view.
`postMessage("reset", "modelViewer")` returns to those authored values after
a drag, including when a view button writes the same values again. The
record's settled camera values can be saved and bound back as a named view.
`interpolationDecay` is milliseconds, 50 by default; use 0 to jump, including
when the app honours the person's reduced-motion preference.

`cameraControls` is off unless written. On, drag to orbit, pinch or wheel to
zoom, two-finger drag or a modified/right-button drag to pan; focused, use
arrows, Shift + arrows and Page Up/Down. `disablePan` and `disableZoom` stop
those camera moves. The canvas reserves all touches and wheels in its box
at mount, even with zoom disabled. In a scrolling page, leave room beside
it to scroll. To change input mode, mount another canvas, as
[the scrolling fixture](../packages/model-viewer/test/fixture/scrolling.contract)
does. With controls off, that fixture picks from `pointerup` by posting
`pick <offsetX> <offsetY>` to the surface.

Each `ModelNode` styles its named node and descendants. A deeper entry wins;
for the same name, the last wins. The whole entry wins, without merging
fields. `color=""` keeps material colours; otherwise use a CSS colour, with
`opacity` from 0 to 1 and `visibility="visible"` or `"hidden"`. System
colours such as `AccentColor` need platform context and are refused.
Unnamed nodes use `#<index>`; duplicate names share a style.

For the faded-behind style, mark the shell `occluder` and its inner parts
`revealed`. The inner part draws at `occludedOpacity` where the shell hides
it. Occluders are always opaque: use `occlusion="none"` when you want a
translucent shell instead. A tap picks the revealed part through an
occluder, but ordinary opaque geometry in front still blocks it. Hidden and
clipped geometry, and non-occluders at zero opacity, cannot be picked.
`message=pick` receives the deepest mesh node's name, or `""` for a miss.

`clipPosition` is a point on the plane, in model coordinates; its `auto`
axes use the model's centre. `clipNormal` points towards the half that
stays. `""` disables it. Drawing, picking and hotspot anchors share the cut;
the cut faces are not filled.

A `ModelHotspot` anchors a direct canvas child by `testId`. Its position is
in model coordinates; `position=""` uses the node subtree's bounding-box
centre. `normal=""` skips the facing test. Labels follow the camera and dim
to `minHotspotOpacity` (0.25 by default) behind opaque geometry outside
their own subtree, or when their normal faces away. They stay pressable
and accessible while dimmed; off-canvas, behind-camera, hidden-node and
clipped anchors hide them. Write a named group and label on the canvas,
and give hotspot buttons the same picking action as the model. On the web,
a label that writes `filter` overrides its occlusion fade; put that filter
on a child inside the label instead. iOS keyboard focus skips hotspots;
VoiceOver can reach them. View buttons provide a touch alternative to orbit.

`src` also accepts `app:/data/…`, `app:/cache/…` and `app:/tmp/…`. Data code
downloads or imports a GLB, writes it under its `fs.write` grant, and returns
the path to bind. Reading that path needs no surface grant. See
[the fixture's cacheModel source](../packages/model-viewer/test/fixture/app.ts)
and its scrolling route for a file created at runtime. Direct `https:`
sources are refused. Names are ASCII, at most 128 bytes after removing
`assets/`, with no `.` or `..` path part; files are at most 64 MiB.

The reader supports `KHR_mesh_quantization` and `EXT_meshopt_compression`.
It draws static triangles with material base colours. `OPAQUE` (the default)
ignores material alpha; `MASK` keeps or drops the whole primitive at
`alphaCutoff` (0.5 by default). Both use material opacity 1; `BLEND` uses
the base colour factor's alpha. Node style `opacity` multiplies that material
opacity, except for occluders, which stay opaque. Textures, animation, skins
and morph targets are ignored. `.gltf`, sparse accessors and other required
extensions are refused. On the web, parsing blocks the page once; native
parsing runs off the frame thread.

Read `exactSurface("modelViewer")` with the imported `ModelViewerState`:

| Field | Use |
|---|---|
| `presented` | Hide the loader after the current picture is presented. |
| `src`, `loaded`, `error` | The bound source, whether it loaded, and its error sentence (`""` on success). |
| `triangles` | The displayed model's triangle count. |
| `nodes` | Names and parent names (`""` at a root), for a parts list. |
| `cameraOrbit`, `cameraTarget`, `fieldOfView` | The last settled camera, ready to save as a view. |
| `cameraView` | `front`, `right`, `back` or `left`, optionally prefixed `upper-` or `lower-`. |

A replacement keeps the old picture while loading. Failure clears it and
sets `presented=true`, `loaded=false` and `error`. The empty frame ends the
loader; show the error text that remains. The record belongs to the first
live canvas of that surface name; each canvas's picks still reach its own
handler. Import the package's shapes: records entering a GPU surface are
positional, so their declaration order matters.

The generated fixture is the tested model. Web drawing needs WebGPU. tvOS
shows the model and accepts app view buttons, but has no remote orbit or
focusable hotspots. Linux has no screen-reader bridge. Android, Windows and
physical-phone behaviour remain unqualified; watchOS and the terminal have
no GPU surface.

## Native SDK dependencies

An Apple implementation names Swift Package Manager products in its
`apple/exact.json` (LLP 1133.001 D9, expo/exact#751):

```json
{
  "swiftPackages": [{
    "url": "https://github.com/apple/swift-collections.git",
    "exactVersion": "1.1.4",
    "products": ["DequeModule"]
  }]
}
```

An implementation can ship a Swift package with `{"path":"LocalKit","products":["MapKitBridge"]}`.
Write directory names separated by `/`, relative to `exact.json`, without spaces, `.` or `..` components.
Links must stay inside the npm package. Its files count as native inputs because the Swift manifest can read them.
SwiftPM evaluates `Package.swift` during locking and building. By default, Exact uses the same SwiftPM
manifest sandbox as a normal build: on macOS it permits file reads and restricts writes and network
access, and covers manifest evaluation only. When `EXACT_EXTERNAL_SANDBOX=1` is set on macOS, Exact
passes `--disable-sandbox` to SwiftPM so macOS does not refuse a nested sandbox, and manifest write and
network restrictions depend on the outer sandbox profile
([Exact developer reference](reference.md#build-an-ios-app-on-a-ci-machine)). SwiftPM supplies no
equivalent manifest sandbox on Linux.
The package must declare the products. A target those products use on an Apple destination must have no
`unsafeFlags` setting for that destination. For every remote dependency,
require an exact version in `Package.swift` and list the same URL and version in this `swiftPackages` array.
For an app's own `modules/apple/*.swift`, put URL entries under `host.ios` or `host.macos` in `app.json`.
Swift imports the product's modules normally. After changing declarations, bindings or used interfaces,
run `bun exact.mjs lock`. All Apple destinations share the app's `Package.resolved` for remote packages.
Review and commit it. A build disables automatic resolution and checks every remote pin. A local-only
graph needs no Swift lock. Conflicting paths, URLs or versions for one identity name both declarations.
Lock discovery follows the compiled plan, including views placed through Contract libraries.
SwiftPM verifies binary targets by checksum. One shared dynamic library links the products used by the
app and its bound implementations. It loads with its first consumer and keeps one copy of SDK state.
A dynamic framework a package brings, such as `Sparkle.framework`, goes into
the Mac app's `Contents/Frameworks` whole, with its helpers and XPC services;
`exact release` signs each inside out with the Developer ID and the hardened
runtime ([Mac binary updates](recipes/mac-binary-updates.md)).
App-local `.xcframework`s remain supported. Package resources ship with the
app and are available through `Bundle.module`. SDK privacy manifests and the
requesting implementations' declarations accompany the shared library and
dependency dylibs. CocoaPods is not supported.

Android implementations declare pinned `group:artifact:version` coordinates
in `android/exact.json`'s `maven` array; an app's own Kotlin uses
`host.android.maven`. See [Maven libraries](../host/android/README.md#maven-libraries-one-locked-verified-gradle-graph-llp-1133008-d8-item-5)
for the shared Gradle graph, lock and verification files.

A coordinate that is not on Google's Maven or Maven Central needs a repository declared in
`host.android.mavenRepositories` in `app.json`, or in `mavenRepositories` in a package's
`android/exact.json`. Each entry is `{ "url", "groups" }` and nothing else. The `url` is HTTPS
with no credentials, query, fragment or whitespace. `groups` is a non-empty list of Maven groups
of at least two segments, exact (`com.mapbox.maps`) or a subgroup prefix (`com.mapbox.*`). The
repository serves releases of those groups only, after Google's Maven and Maven Central, and its
coordinates join the locked, verified graph. The build refuses a group that overlaps a reserved
group (`dev.exact`, `androidx`, `com.android`, `com.google.android`, `org.jetbrains.kotlin`,
`org.jetbrains.kotlinx`, `junit`, `org.robolectric`), a group that two different URLs claim, and
any `mavenRepositories` when no pinned `maven` coordinate exists.

A package whose library needs an AndroidX `ComponentActivity` declares an entry in
`activities` in its `android/exact.json`, with `"private": true`: the activity is unexported,
takes no `actions`, and has an optional `theme` of `"translucent"` (the default) or `"opaque"`.

### A package's configuration

A package that needs a value from the app, such as a vendor SDK's API key or a
tile server, declares it per target in its interface's `exact.json` (LLP
1133.021 §9 item 7):

```json
"config": {
  "android": { "apiKey": { "type": "env", "required": "release", "missing": "yandex-mapkit-key-missing" } },
  "ios": { "apiKey": { "type": "env", "required": "release", "missing": "yandex-mapkit-key-missing" } },
  "web": { "tiles": { "type": "string", "required": true }, "maxZoom": "number" }
}
```

A target is `web`, `android`, `ios`, `macos` or `tvos`; each is declared on its
own, since a package binds per target. `type` is `string`, `number`, `boolean`
or `env`, and `"maxZoom": "number"` is short for `{"type": "number"}`.
`required` is `true` or `"release"`, and `missing` is the error code a build
without the key reports (else `bake-config-missing`).

The app gives the values in `app.json`, under the interface's name and the
target. A key typed `env` names the environment variable that holds its value:

```json
"packages": {
  "exact-yandex-mapkit": {
    "android": { "apiKey": { "env": "YANDEX_MAPKIT_API_KEY" } },
    "ios": { "apiKey": { "env": "YANDEX_MAPKIT_API_KEY" } }
  }
}
```

For a test key, put an override in the development section of `app.json`:

```json
"development": {
  "packages": { "exact-yandex-mapkit": { "ios": { "apiKey": { "env": "MAPKIT_TEST_KEY" } } } }
}
```

A development-trust build uses that variable for `apiKey` and keeps the
base values of other keys. A declared key may appear only in the development
section. Production reads only the base variables and values, including for
`"required": "release"`. An unset override variable leaves an optional key absent and
refuses a build that requires the key. The package reads its target's selected
values from its context. See the [package context](reference.md#package-configuration)
for the build's `development` fact.

An Android APK built with `--release` alone includes the Android overrides from
`development.packages`, even when signed with an upload key. Use `--bundle`
for a production App Bundle or set `EXACT_UPDATE_TRUST=production` with
`--release` for a production-trust APK.

| Target | What the package reads |
| --- | --- |
| Android | `context.config`, a `JSONObject` on `ExtensionContext` |
| iOS, macOS, tvOS | `context.config`, a `[String: Any]` on `ExactPackageContext` |
| Web | `config`, an object passed to `implementation({ config })` |

```kotlin
val key = context.config.optString("apiKey")   // "" when absent
```

```swift
let key = context.config["apiKey"] as? String
```

Every build refuses these, naming the key and never its value:

- `bake-config-type`: a value of another type than declared, such as a key
  written into `app.json` where `{"env": "…"}` is declared.
- `bake-config-unknown`: a key the interface does not declare for that target.
  The error suggests the nearest declared name.
- The declared `missing` code: a required key with no value. A key that is
  `"required": "release"` is required only in a release build. On Android, that
  is `--release` or production trust. On Apple, it is production trust
  (`--release`, or `EXACT_UPDATE_TRUST=production`) or a distributed build
  (`--distribution`, or an archive that is not `--development`). On the web,
  it is a site to host (`--out`).
  Any other build without the key warns and builds; an Android `--release` build
  still refuses it even under development trust.

An `app.json` entry for a package that is not installed is a warning.

An `env` reference keeps the value out of the repository. Each value selected
for this build ships inside the APK, the IPA or the page, and anyone with the app
can read it, as with a setting an app reads through `import.meta.env` (LLP
1153 D4). A value that must stay secret belongs on a server. Restrict a vendor key to the
app instead: by package name and signing certificate for Google's keys, or by
bundle id where the vendor offers it.

A native app's configuration is part of its binary. Changing a value, or the
value of a variable it names, needs a new binary, and `exact deploy` and
`exact push` classify the change that way. The binary's receipt records an
`env` value only as its SHA-256. Publishing an update therefore needs the same
variables set as the build had.

**A vendor SDK that reads its key from the Android manifest.** An `android` key
may also fill a `<meta-data>` the SDK reads by its own name:
`"metadata": "com.google.android.geo.API_KEY"`. The name must be on Exact's
list (`CONFIG_METADATA` in `scripts/android-manifest.mjs`), which today holds
only the Google Maps SDK's key. Two bound packages may not fill one name. A
package that needs another name asks for a row. An SDK that takes its key in
code, such as Yandex MapKit's `MapKitFactory.setApiKey`, needs no row.

### A package's storage and session

A package's implementation finds the session's directories behind `app:/data`,
`app:/cache` and `app:/tmp` on its context: Swift `ExactPackageContext.data`, `cache` and
`temporary`, Kotlin `ExtensionContext.data`, `cache` and `temporary`, the Linux host's
`Context::data()`, `cache()` and `temporary()`. They are the app's own, and under the
agent the drive's store, which a named store (`EXACT_AGENT_STORAGE`, `open({storage})`)
keeps across the drive's launches. The sessions of one app share them, so what a package
keeps for one session (a local replica) goes under the session's `label`, which is the
same at every launch: the name the embedder gave the session (`makeSession(label:)`; the
sample host's `a` and `b`), and in an app `main` (a later Mac window `window-2`,
`window-3`, in the order they open). `session` is unique only within the process and
`hostSession` new at each launch; key nothing durable by either.

An admitted `app:/` path that a source passes resolves on the same context: Swift
`ExactPackageContext.file` for a file and `directory` for a directory, Kotlin
`ExtensionContext.file` and `directory`. The destination may be missing, and the package
creates it; an existing destination of the other kind is refused, as is a path that
leads through a symbolic link. The result is a path, not an open handle, so a package
opens or empties it promptly (LLP 1133.009 D10).

A package asks the same context for a file the app ships under `assets/`, by its path
there with or without the leading `assets/`. The rest of the path is printable ASCII, at
most 128 bytes, with no `\`, no `:` in its first segment (a URL such as `data:,pin` or
`app:/data/pin.png` answers nothing), and no `.`, `..` or empty segment. It is answered
from the generation the app runs; any other path, or one where that generation has no
regular file at exactly that name (letter case included), answers nothing (LLP 1067.001
D1, D5):

- Apple: `ExactPackageContext.asset(_ path: String) -> URL?`, a file URL from the bundle,
  the development build or a verified update, on any thread. The file stays readable
  until the session ends.
- Android: `ExtensionContext.asset(path: String): File?`, the file extracted from the
  APK, or this process's copy of the file a signed update lists, checked against its
  signed card, at its name in that update's tree, so files resolved together sit as they
  do in `assets/`. The copy is in the app's cache directory: it stays readable while the
  process runs unless Android clears the cache to free space, and asking again copies it
  anew.
- Web: `context.asset(path)`, the URL an `<img>` loads that file from in this build or
  release (content-hashed where the plan names the file), or `null` (including for
  dot-prefixed segments, which web servers never serve).

### A package source on the web

When a package has no web implementation, a source in its `exact.json` can
still answer with `substitute.default`. An optional source can declare
`"default": null` to answer `none`. A source that lists `"web"` in
`substitute.unsupported` fails with `NotSupportedError` even if it has a default.

For a status that stays readable, use `"targets": {"web": {"available": false}}`
inside its `substitute`. The other fields keep their default values. List
`"web"` in `unsupported` on the operations that require the missing platform feature.

A send that answers nothing (`"answers": null`) does nothing on a target its
`unsupported` lists, and on one outside its implementation's `targets`. No
implementation is called there. The journal says `<name>: not supported on
<target>, where each call does nothing` once, which is not a refusal, and a
call from data code rejects with `NotSupportedError` (LLP 1133.004 D5). Its
grants are checked first, so a missing grant is refused on every target. A
send that answers a value is not skipped: an implementation bound on the
target is asked, and with none the send fails with `NotSupportedError`.

### Listed input origins (`"origin": {"input": [...]}`)

A package `exact.json` source or answering send may restrict admission to specific person input kinds with `"origin": {"input": [...]}` declared on the entry, never inside `substitute`, on an event or on a member (LLP 1133.002 D14). `origin` may carry only `input`, a non-empty list of distinct kinds from `"window"`, `"shortcut"` and `"pointer"`.

A call to a listed name is admitted only when the person's input that began it is of a listed kind, and no tool, wake or background action is among its causes; anything else fails `NotAllowedError` with `person-required`. `window` is a press in the app's window while the page shows. `shortcut` is the press of a chord a live `globalShortcut` read registered (`@exact/global-shortcuts`), when the app's `device.global-shortcuts` line admitted that read: the agent's `tap @ref`, or the platform's hot key naming that read's registration. `pointer` is a `globalpointerdown` or `globalpointerup` edge from a live `globalPointer` registration (`@exact/global-shortcuts`) admitted under `device.global-pointer` once its read answered `listening: true`. Until its last reader leaves, a registration keeps every cause admitted to it in a commit that stood: once a control's press or data code has read a `globalShortcut` too, no press of it carries `shortcut`. Timed input evidence (`shortcut` or `pointer`) stands for 5,000 ms on the session's clock from when the edge arrived, hidden page included (`globalShortcut`'s release carries none). A mutation's `then` and a queued send keep it while it stands, and a live registration source declaring `"raises": {"events": [...], "installed": "..."}` keeps it on the joining resource read (a refresh by an already-joined reader is not judged again, while data code is always refused); a task, a timer, a sequence, or a non-registration resource does not.

The runner numbers each registration (LLP 1133.002 D14) and sends the number with every read of it, as `registration`. A package whose read installs a platform callback captures that number during the read and names it on each event the callback raises: Swift's `context.registration` with `context.emit(name, args, registration:)`, and Rust's `context.registration()` with `emit_for` or `desktop::activate_for`. Such an event runs under its registration's causes. A registration closes once no reader asks with its argument group (`id` and `keys` for `globalShortcut`, or the normalized options for a `"raises"` source). An event carries heard input only once an answer to the read said its installed field (`registered` or `raises.installed`) is `true`. An event naming a registration that has closed is dropped and journaled, one still waiting to be heard included, as is one naming a registration whose read was refused, failed or answered false. For `globalShortcut`, each press heard is owed one release, heard even after its registration closed, and an event naming no registration or a pre-reload registration carries no input; for a `"raises"` source, every listed event is an edge with no owed release, unnumbered or pre-reload events are dropped, and a runtime reset releases open `"raises"` registrations. A `globalShortcut` read must give `id` and `keys` as strings; data code's that does not is refused `TypeError`.

Only plain listed rows are admitted: `request` is omitted or `false`, `sync` is absent, the source is neither built-in nor shared, the declared name is not reserved (`exact:*`, `#`, empty), and the row's merged settings carry only `origin`, `grants`, `nameGrants`, `unsupported`, `implementationTargets`, `implementationOverrides`, `owner`, `from` naming itself, an optional single non-asking `permission` object with `denied` and `whilePrompt` (no `requires`, `choices`, or wildcards, evaluated after input evidence without opening a ticket), and on a live source `raises` (`{"events": [...], "installed": "..."}`). In the compiled plan, no placed package view or agent implementation (`"substitute": "implementation"`) may share its extension, and no other row may share its key or name it via a `sync` alias, an `agent` word, a runner-constructed name, or settings.

Web builds (JS and wasm), browser dev reloads and web boots refuse any main or entry plan with a listed row (`web-listed-input`); scalar `"origin": "input"` stays available on the web. `exact contract build` reports the same refusal for an app that ships on the web (named in `app.json`, by no platform named, or by an authored `web/Cargo.toml`), a game included, whose web build is the wasm target; an app that does not ship on the web keeps the shared bake and TypeScript checks. A widget's or a terminal's plan (`--entry`, `--surface terminal`) is not the web's, so its build reports no web refusal and checks `app.ts` as for an app the web does not ship. Native builds add `listedInput` to compatibility inputs and artifact requirements only when a plan carries a listed row, keeping unrelated cohorts unchanged.

### A package's native module, library and web assets

A package fills the data module's one native module (`native.call` in `app.ts`) from the
`exact.json` at its root, whatever its `exports` "." names (LLP 1154 D2, D3):

```json
"native": {
  "rust": "native/lib.rs", "class": "Vault", "link": "vault",
  "library": { "aarch64-apple-darwin": { "url": "https://…/vault.xcframework.zip", "sha256": "…" } }
},
"web": { "assets": ["web/device.wasm"] }
```

`rust` is the shim's root file, relative to `exact.json`, and `class` a type in it that
implements `exact_js::NativeModule` and has `fn new(app: &str) -> Self`; the shim names only
`exact_js` and `std`. A native build joins it to the app's crate and attaches it (an app with
its own `Cargo.toml` writes `.with_native(exact_native)` in `embedded_data`). Its
`configure_storage` gets the app's roots and `sqlite(path)`, which admits `sqlite.open` under
the app's grants and answers a `SqliteFile` guard: while the module holds it, the app's own
`storage.sqlite` is refused the file, so a shim closes its own SQLite before dropping the guard,
on its close operation and in `Drop` (the host drops the module on reload).
`library` pins one `{url, sha256}` per Rust target of a dynamic library named `link`: for
Linux a shared object whose SONAME is `lib<link>.so`, for Apple a zip of one `.xcframework`
whose slice is `<link>.framework`, installed as `@rpath/<link>.framework/…`. The build
fetches it by its hash before Cargo, links it from the shim's `#[link(name = "<link>")]`, and
carries it beside a Linux executable or, signed, in an Apple bundle's `Frameworks`.
`web.assets` are served at `/assets/<package>/<path>`, captured with the package's code when
`app.ts` imports it. Each of these fails the build by name: a wrong hash; a target `library`
does not list; two dependencies declaring `native` (`bake-native-twice`).
`packages/fixtures/vault` is a whole one, its library built by `test/library.mjs`.

### What a package may ask of the Apple host

A package's native code cannot reach three things only the host owns: the app's Info.plist,
its signed entitlements, and the system's calls on the app and scene delegates. Each is a
closed list in exact2 (LLP 1133.001.000). A package opts into entries on a list and never
adds one, so installing a package never changes what the app is trusted with; a package
that needs an entry the lists lack asks exact2 for one. Nothing here reads the package's
scope: a package kept outside this repository takes its author's (`@fixture/invites`, a
whole one under `packages/fixtures/invites`), and `@exact/` names exact2's standard library.

**Info.plist keys.** A package's Apple implementation (`apple/exact.json`) adds to the
Info.plist of every app that uses it, whether or not the app grants a device. `plistKeys`
sets a key to a value, and only a key on the Apple host's allow-list, with the one value the
list gives it (`PLIST_KEYS` in `host/apple/plist.mjs`), for the platforms it names:

```json
"plistKeys": { "SKIncludeConsumableInAppPurchaseHistory": true }
```

`plist` names a dictionary keyed by the strings keys the app passes to one call's
option, each valued by its base-locale text:
`"plist": { "NSLocationTemporaryUsageDescriptionDictionary": "requestPreciseLocation.purposeKey" }`.
The build refuses, naming the package, a key not on the list, another value, a `plist`
entry that is not `"<call>.<option>"`, and any key the build itself writes. An app has
no Info.plist field of its own.

**Entitlements.** A package has no field for one. Its interface's `grants` lists the device
rows (`runner/src/device.rs`) its names need, as alternatives; a name that needs a row of its
own lists it in its own `grants`. An app that uses such a name without the line gets
`grant-missing` naming the line, and at run time the name is refused `NotAllowedError`; the app
writes the line, the build signs the row's entitlements, and `exact deploy`'s reach table shows
it. `device.shareplay`, added for such a package, signs Group Activities'
`com.apple.developer.group-session` on iOS and, under a provisioning profile that allows it,
on the Mac; not on tvOS. A Mac build without such a profile signs none and still ships.
`device.cloudkit` names no purpose and derives the container `iCloud.<bundle id>`;
`device.cloudkit iCloud.<name>` selects another container. A second container is refused.
On iOS and iPadOS, and under a provisioning profile on the Mac, it signs
`com.apple.developer.icloud-services = ["CloudKit"]`,
`com.apple.developer.icloud-container-identifiers = [<container>]` and
`com.apple.developer.icloud-container-environment`: `Development` under a development
signature, `Production` under a distribution signature, including an archive.
The profile must allow CloudKit and the selected container by value. It grants no push,
background notification mode or iCloud Documents entitlement. tvOS, App Clips and extensions
sign none. A Mac release without a suitable profile ships with CloudKit unavailable and
claims no shares. A package receiving shares declares the host event below.
`device.icloud-kv`, for an app module that uses `NSUbiquitousKeyValueStore`, names no purpose
and signs `com.apple.developer.ubiquity-kvstore-identifier` with the app's application
identifier (`<team prefix>.<bundle id>`, `SIMULATORX.<bundle id>` on a simulator) on iOS and
tvOS and, under a profile that allows it, on the Mac. Its App Clip and extensions sign none. A
device build needs a profile with the iCloud capability; a Mac release without one is refused,
since the store would keep its values on that Mac without saying so.
`device.sensitive-content-analysis`, for an app module that uses `SCSensitivityAnalyzer`, names
no purpose (the framework has no usage key; whether it analyses is the person's own setting,
`analysisPolicy`) and signs `com.apple.developer.sensitivecontentanalysis.client` as
`["analysis"]` on iOS and, under a profile that allows it, on the Mac (macOS 14 and later); not
on tvOS, and nothing on Android, Windows, Linux or the web. A device build needs a profile with
the Sensitive Content Analysis capability; a Mac release without one is refused, since the
analyzer would report nothing as sensitive.

**Host events.** A call the system makes on a delegate, held by ExactKit until the package
that takes it drains it, even when it came before the package's module loaded. The list is
`HOST_EVENTS` in `host/apple/plist.mjs`; ExactKit's `HostEvents.swift` names the same events.

| Event | Platforms | Delivered by | Needs | Writes |
| --- | --- | --- | --- | --- |
| `cloudkit-share` | iOS, macOS | iOS: the scene delegate's `windowScene(_:userDidAcceptCloudKitShareWith:)`, or the connection options' `cloudKitShareMetadata` when it launched the app; macOS: the application delegate's `application(_:userDidAcceptCloudKitShareWith:)` | `device.cloudkit`, signed in this build | `CKSharingSupported` |

The Apple implementation declares what it takes, `"hostEvents": ["cloudkit-share"]`, and its
interface `"start": "load"`, so an instance exists once the module loads. The build refuses,
naming the package, an event not on the list and one two bound packages declare. An event is
taken where a bound package declares it and the build signs its grant (on the Mac, under the
profile it chose); a taken event's key and `ExactHostEvents`, the names taken, are written to
Info.plist, and for any other neither. At launch ExactKit adds a taken event's delegate methods
by selector; an app that takes none answers none.

Each payload is the system's object, as an `NSObject` the package casts (ExactKit links neither
CloudKit nor GroupActivities), addressed to a session: in an iOS app its one session; on the Mac
the front window's; from an embedder, the session it passes to `ExactApp.hostEvent(_:_:session:)`.
One for a session that has ended goes to the first live session. At most 16 are held per event,
the oldest dropped beyond that, and one identical or equal to one still held for the session is
held once. The implementation takes what is held for its session with
`context.hostEvents.take("cloudkit-share")` and hears each later one as
`ExactHostEvents.arrived` (`userInfo` `{event, session}`, the session its `context.label`). A
test delivers one by posting `ExactHostEvents.deliver` with `{event, payload, session?}`.

### Arranged panes

`arrangement` on a box with two children, the primary and the secondary, makes them
the panes of a `UIArrangementViewController` on iOS and iPadOS 27.1 or later, and is
CSS's layout elsewhere, so write that too (LLP 1188 D3):

```text
row arrangement="split" flex=1 min-height=0
  scroll height="100%"
    …
  column height="100%"
    …
```

`"split"` puts the two side by side in a wide box, stacked in a tall one, and either side
of the hinge; `"overlay"` puts the primary over the secondary and, where the hinge divides
them, the primary at the trailing side or the bottom. `"horizontal"` or `"vertical"` after
either is the one axis it may use. A split that may not use the axis it needs, and one on an
outer display, shows the primary alone, so what a person cannot do without goes in the
primary. To keep both on an iPhone Duo's outer display, split only while the phone is open,
when the inner display has two segments side by side:
`arrangement=(viewport.horizontalViewportSegments == 2 ? "split" : "none")`, with
`viewport` read from `exactViewport()` as in [foldables](recipes/foldables.md).
UIKit allocates the box's border box and stacks the panes, so padding goes on the panes,
and their flex, `order` and `z-index` as the box's items are not read there. A new value updates the same controller, animated on screen;
`"none"`, the default, is CSS.

A box that scrolls, is in a `scroll`, a `list`, a split view's column or another
arrangement, holds a stack, or has not two children (neither a dialog nor a popover) is
CSS's: the build refuses what the source proves, and `logs` names the rest. Keep tabs and
stacks around an arrangement. A list beside its detail is `navigationSplit`.

For UIKit's dimensions and placement, an element hatch can call
`element.arrange(using: controller)` with a `UIArrangementViewController` configured
with `UISplitArrangement` or `UIOverlayArrangement`, which the box keeps until the hatch
passes `nil`. Give an arranged box a definite size, such as `height="100%"` in a sized route;
allocated children do not give an auto-height parent its height.

A `true` result accepts the request; UIKit lays it out when the owning container
is available. `false` means the element is unavailable, it does not have exactly
two valid children, or a new controller is already attached or has populated
content slots. Once accepted, the request uses CSS while the element
does not have exactly two valid children, then resumes native layout when both
return. Child order and replacements follow the authored tree.

The first child is UIKit's primary pane and the second is its secondary pane.
Exact supplies their child controllers and manages the arrangement's content
slots and containment. Supply a detached controller with empty slots; reuse that
controller for configuration changes. Call UIKit's `updateArrangement(_:animated:)`
to change axes, split or overlay behavior, dimensions and placement properties.
An animated change, from a UIKit action or the hatch's `changed`, moves the panes' content with the panes.
Exact does not translate those settings. Navigation stays in the enclosing controller.
UIKit may hide a pane when the allowed axes do not suit the current display.

```swift
let arrangement = UIArrangementViewController()
arrangement.updateArrangement(.split.axes(.horizontal))
element.arrange(using: arrangement)

// A later menu action changes the same controller, keeping the authored panes.
arrangement.updateArrangement(.overlay, animated: true)
```

UIKit's `.intrinsic` dimension measures each pane's authored content under the
proposed constraints, including text wrapping and resolved pane margins.
Content and margin changes update the measure; the allocated pane size remains
UIKit's. Automatic, absolute and fractional dimensions use UIKit's sizing rules.
Under `.intrinsic`, a pane's percentages on the axis its split sizes along are cyclic:
a percentage size measures as `auto`, a percentage maximum as `none`, and a percentage
in a minimum as zero. So `height: 100%` measures as the content's size, not the whole room.
Inside the pane, the containing block is the size UIKit allocates, and a percentage resolves
against that size.

Each pane is laid out as a root in the space UIKit gives it: an automatic width fills
that space and an automatic height is the content's, so a pane scroller without a
height or a maximum height does not scroll. Give a pane that should fill its
allocation a height such as `height="100%"`.

UIKit lays an arrangement out under the iPhone Duo's side bar, its halves meeting at the
hinge, and each pane clears the bar itself. Write nothing for the bar: the box an arrangement
is mounted in reaches its route's edges, and each pane is a content owner that clears its own
band, so a pane scroller's indicator lies at the display's edge and its content clear of the bar.

Use a bounded scroller in each child for independent scrolling. The first visible
vertical scroller is the default title and scroll-to-top target; `navigationScroll`
can name another. UIKit owns bar minimization, safe-area changes, each pane's
scroll-edge effect and navigation transitions. Arrangement adoption leaves the
route's native navigation policy unchanged. The route hatch receives the enclosing
controller, so title and bar settings use UIKit directly:

```swift
let item = route.controller.navigationItem
item.largeTitleDisplayMode = .automatic
item.navigationBarMinimization.minimizationBehavior = .onScrollDown
item.navigationBarMinimization.safeAreaAdjustment = .automatic
```

Set only the native properties the app needs to change. For a fixed header, set
`minimizationBehavior` to `.never`. Select the bar's scroll view with
`route.controller.setContentScrollView(_:for:)`. An explicit native selection
survives authored layout updates. Passing `nil` makes the edge automatic again, as
in UIKit, and Exact selects as on a route the app never touched: for the top edge
the scroller `navigationScroll` names (none when it names no scroller), else the
first visible vertical one, when it sits under the bar (none when content other than
control bars sits above it), and for the bottom edge the scroller at the route's
bottom.
`contentScrollView(for:)` reports Exact's selections too, so it does not tell an
automatic edge from a selected one. UIKit takes a selection for the top and bottom
edges only: it ignores a selection for a side edge. The two edges are independent:
the setter `setContentScrollView(_:for:)` takes `.all` to select both, while the
getter `contentScrollView(for:)` takes only `.top` or `.bottom` and raises an
exception for a side edge or `.all`.
For example, a menu action can select the secondary pane after the arrangement
has mounted:

```swift
if let scroll = arrangement.viewController(for: .secondary)?.contentScrollView(for: .top) {
    route.controller.setContentScrollView(scroll, for: .top)
}
```

A pane's view controller reports its scroll view only while UIKit insets the pane, so it
reports none for a pane UIKit hides. A pane `scroll` with an element hatch always has its
scroller in the hatch's `element.scrollView`.

The route hatch's `contentScrollView` is the route's content scroll view when it is
read, the one a status-bar tap scrolls while the route is active: an app's top-edge
selection, an app-owned `UIScrollView` included; else, where the route has a
`navigationScroll`, the scroll view of the element it names, or nil when no element
carries the name or it does not scroll; else the scroll view of the route's first
vertical scroller; else the route's own viewport, which an unpresented route has
when the navigation root scrolls or native chrome uses
`interactive-widget="resizes-visual"`; else nil. A native list's scroll
view is its collection view. UIKit's
`contentScrollView(for: .top)` reports Exact's scroller only while it sits under the
bar. UIKit's bar follows a selection at once. Exact's own layout of the route follows
it (the scroller its title collapses with, the scroll views UIKit insets, and the
route's clearance) at the route's next layout or as the route appears. A selection made
during a push or a pop on screen, a presentation or a dismissal, on a route that does not
appear in it, follows when it ends, unless a batch meanwhile prepares the route's stack; a
transition that a stack off screen keeps until its tab shows again does not hold it.
Until then, after a nil, `contentScrollView(for:)` returns nil, while the route
hatch's `contentScrollView` already names Exact's automatic choice.

The containing navigation controller still owns one shared navigation bar. UIKit
decides where its large title and each pane's edge effect appear; the panes keep
their own scroll offsets and safe areas.

Declare the hatch for its platforms in `app.json`. Keep navigation outside the
arrangement and avoid nesting it in authored scrollers or other native layout
containers ([Apple's containment guidance](https://developer.apple.com/documentation/uikit/uiarrangementviewcontroller)).
Keep the same children mounted when switching between native and CSS layouts, so
folds and resizes preserve their controls, bindings and state. Older systems and
other hosts use the authored CSS layout. Duo Lab's
[Panes screen](../apps/duo-lab/arrangement.contract) says `arrangement` and lays its panes
out by the segments in CSS elsewhere. Duo Lab's
[Arrangement screen](../apps/duo-lab/arrangement-view.contract) sets title display, bar
minimization, safe-area adjustment and the bar's scroll view through the
[route hatch](../apps/duo-lab/modules/apple/ArrangementOptions.swift). See Apple's
[arrangement guidance](https://developer.apple.com/design/human-interface-guidelines/designing-for-iphone-duo).

## Routes and web documents

Declare at most one `routes <slot>` in the app's root file. Each row names an
absolute path pattern, optional tab membership, parentage by indentation, and
optional rendering/activation policies. `notfound` is a bare fallback: with none, the
compiler writes it and a "Page not found" screen with a way home (the location keeps its URL);
write it to draw your own. Do not redeclare the implicit router state with `state`.

Assign the results of `open`, `push`, `replace`, `go`, `select`, or `back` to that
router state. Use `path("route", args…)` to construct checked locations. A
template literal as a location is refused (`route-template`) and a string literal
is checked against the table, but any other computed string is not checked, so
always build locations with `path()`. A route's parameter fields are strings, with
empty strings for absent fields. `select` takes a tab name, not a URL.

`open` replaces the destination tab's stack with its declared route chain, from
root through destination, and leaves the other tabs as they were. For a direct
child this is `[root, child]`, so Back returns to the root; deeper destinations
retain their declared intermediate ancestors. Use `push` to retain the visited
screens instead. Signing out of an app with tabs, `open(nav, "/")` alone keeps the last account's
screens in the other tabs: open each tab's root, the tab to land on last,
nested because an action's writes land when it ends
(`nav = open(open(nav, "/history"), "/")`).

`for entry in stack(nav) key=entry.id` gives retained screens their identities.
Bind the host's navigation root and per-entry `navigationKey`s as the
[router fixture](../contract/corpus/routes.contract) demonstrates. Test back,
tab switching, the same-URL push, external navigation, and route parameters.

Exact's web servers use declared routes for file-like deep links: `/profile/:handle`
admits a navigation to `/profile/photos.zip`. Existing public files win; unmatched
file paths stay 404, even with `notfound`.

A route literal may hold Unicode and spaces as they are (`"/item/café"`) or escaped; a pattern may
not end in a space, which a browser trims: drop it, or write it `%20`. A literal spells an escape
as a browser sends it: the router matches a path only as written, while a host serves every
spelling from one file. An escape of a character a URL carries as itself (`%41` for `A`) or one
in lower case (`%c3`) is refused (`route-pattern`), naming the spelling to write. A
`render=build` page is written at its path decoded (`/item/caf%C3%A9` to
`item/café/index.html`), but for what no file name may hold on every system, which stays escaped:
a separator, `%`, `<>:"|?*`, a control character, a trailing dot or space, and a Windows device
name's first letter (`/docs/con` to `docs/%63on/index.html`). `serve` looks pages up by that
name; two pages that would share a file are refused.

**A built site, hosted.** `bun exact.mjs web-build --out dist` writes the site to `dist/`, a
release build as deploy makes one (no agent mode): a page for each `render=build` route
(rendered under Bun unless the app has a render entry of its own), `404.html` for a `notfound`
route rendered so, `shell.html`, and `routes.json`, the route table in the plan's order with each
route's pattern, render policy and `notfound`. When the app has static media (`img`, `video`
and `audio` sources, a `video` poster), `routes.json` also holds `mediaAssets`, each media
file's content hash, and the render server writes the hashed URLs into the pages it renders.
The output directory must be new, empty, or contain an earlier Exact web build, and must not itself be a symbolic link.
A route whose render draws randomness
(`crypto.getRandomValues` or `crypto.randomUUID`, for example) cannot be `render=build`, since
its page would give every reader the same random values: the build fails, naming the route;
declare it `render=request` or `render=client` instead. A `notfound` route declared `render=build`
renders at `/404.html`, so a route whose pattern matches that location, such as `post "/:slug"`,
fails the build, naming the route: give it another pattern or declare the `notfound` route
`render=request` or `render=client`. An app with routes also gets `robots.txt`, which
allows every path, and with `app.json`'s `app.origin` a `sitemap.xml` of the pages made at build,
by the render server's rule: not the `notfound` page, a page whose status is neither 200 nor 503
(a render at its deadline), or one whose `head` says `robots="noindex"` or `"none"`. A page rendered per request is not made at build, so the built
sitemap does not list it. A declared route at `/robots.txt` or `/sitemap.xml` keeps that path
instead of a generated file. Inside the app, `--out` is `dist` (or a path under `dist/` or
`target/`), which no build reads as source; the build it replaces is kept beside it in
`dist.gen` while a page sent from it may still ask for its files, and `--out` refuses a directory
beside which something else holds one of those names (`dist.gen`, `dist.previous`, `dist.lock`).
`bun exact.mjs serve dist` serves it on 127.0.0.1 (`--lan`: every interface), and any static
host serves it by the same rule: a file at the path; else, for a browser's navigation to a path
a route matches, `shell.html` with 200; else `404.html` with 404. A host with a single fallback
page serves `shell.html` for every page it lacks, and the client draws the `notfound` route. A
rendered page served at a path that is not its own, `404.html` or `index.html` as a host's
fallback, starts its runtime after first paint, whatever its `activate`, and draws the path asked
for. For
a route declared `render=request` or `cached`, the home route's too, `serve` renders the page for
the request under Bun from the build it serves (a `cached` page kept 60 s), so it arrives with
its data; so is a miss, with 404, when the `notfound` route is declared so. A `cached` page
whose render drew randomness or read the ambient clock is not kept: it is sent
`Cache-Control: no-store` and rendered again for each request. A static host serves
their shell. `serve` renders these pages in one worker thread. A promise rejection that cannot be
traced to its page, or a thread that holds a request and says nothing for 10 s, ends that thread,
not the server: each page the thread held answers 500, or, where its head was already sent, ends as
a failed render does. Files are still served, and another thread starts. `npm start` runs
`bun exact.mjs serve`, which with no directory serves the last
`web-build` without `--out`. A served app builds again before a page when a source
changed, and also when a shared Contract package its build consumed changed (its
entry, its `package.json`, a file it looked up and found missing, or the link
pointing elsewhere). `bun exact.mjs web-build --sizes` shows the JS launch script's
minified bytes by source module, its gzip size, and the Contract bytecode by component. It
needs a JS target build, so it exits 2 for an app that builds the wasm target and under
`--check`.

On Apple, a launch that no link starts opens at the manifest's `start_url`
(for example `"/today"`, `/` by default), as an installed web app does; Apple
builds bake it in. Linux and Windows open at `/` without a launch location.
A launch that a link starts opens where the link goes.

To reopen where the person left off, name the place on the `routes` line from
states the app persists, read synchronously from the store before the first
frame (LLP 1038 D5):

```
routes nav launch=(open and selected != "" ? path("thread", selected) : "")
  inbox "/"
    thread "/conversations/:id"
component App
  state selected = "" persist
  state open = false persist
```

The app keeps `selected` and `open` as the person moves, and the expression
decides where a launch that no link, notification or window named opens; `""`
opens the start. It reads only the root's states, each its stored value or
else its initializer's, never a derive, a resource or the router. A link, a
reload's carried router, a window other than the first and a web page keep
their own location, and a value no route matches opens the start, so a new
version that changed its routes reads the old states and decides in the
expression. On iOS the place shows as a link's does, on top of a folded split.

For a custom scheme, declare `protocol_handlers` in `app.json`, for example
`[{"protocol":"web+notes","url":"/open?u=%s"}]`. The Apple hosts and Android
register that scheme. An incoming `web+notes://auth/callback#done` reaches `/open` with
the complete original URL percent-encoded in `u`; read it with
`searchParam(top(nav), "u")`. The handler needs an `/open` route and a
navigation root with `navigate=`. At cold launch it is the initial location;
when already running, each link fires one `navigate` event in arrival order.
A scheme registered with `host.ios.urlSchemes` or `host.macos.urlSchemes` alone
needs no `/open` route: the link arrives as its path. A non-empty authority is the first
segment and an empty one is none, so `notes://post/42?x=1`, `notes:///post/42?x=1` and
`notes:/post/42?x=1` are all `/post/42?x=1`. Expo's `Linking.createURL("/post/42")`
writes the three-slash form.
For the app's own web addresses, declare `"handle_links": "preferred"` beside
`app.origin` (and `scope`, `scope_extensions` to narrow or widen the claim):
iOS, macOS and Android then open links to them in the app, at the link's path,
once the origin serves the association files the web build writes or prints
(reference.md, "Verified https links").
A drive on macOS, iOS or the Android reader delivers a link as the system would,
without iOS's "Open in …?" alert: `type <root> "web+notes://auth/callback#done"`.
For a packaged-only scheme, use
`[{"protocol":"notes","url":"/open?u=%s","distribution_only":true}]`.
Apple archives and `--distribution` builds register it; local builds omit both
its scheme and template. `--bundle` or `--release` alone does not enable it.
On Android a production build (`--bundle`) registers it and a development
build omits it. Web builds copy this key into the web app manifest, without `http` and
`https`; the browser decides which schemes it supports and whether the
installed app is registered.
A Mac web browser declares `https` and `http` together, each with the same
`url` and the same `distribution_only`: a web link, and an HTML file Finder
opens in the app (as its `file:` URL), reach that template. The person makes
the app the default browser in System Settings. On iOS, `host.ios.webBrowser: true`
registers the pair and signs the managed browser entitlement; Apple approval and
a provisioning profile granting it are required. Without this opt-in iOS registers neither, and
`host.<platform>.urlSchemes` refuses both
([Exact developer reference](reference.md#run-an-app-from-a-terminal-on-macos), its table).

Every route (a node with a `navigationKey` under the root) is a direct child of the
root or of a `role="tabpanel"` named by a direct `role="tab"` child of its first
linked `role="tablist"`, through `aria-controls`. Unlinked tablists do not select
a stack. Routes may pass through `for` and `if`, never another element: the compiler
refuses one behind a wrapper or in an unlinked panel (`lower-route-place`). Make each
route `position="absolute" inset=0`: the hosts hide a covered route, as
`visibility: hidden` does, so an in-flow route still takes its room; a
descendant's `visibility="visible"` does not show through it. A covered
route stays mounted (its nodes are in `tree`, marked `[hidden]`, or `[inactive]`
beneath a sheet, which still shows it), so a `testId` two screens share names
two nodes: give each screen its own (`list-error`, `detail-error`).

Content taller than a native route needs a scroll container. An unpresented iOS
route has a page viewport when its navigation root scrolls, preserving the root's
scroll axes. Under native chrome, `resizes-visual` also supplies a page viewport
that accommodates the keyboard without layout reflow. On iOS that viewport shows
the top edge effect of the list the bar follows, in the list's style: it shows
only while the list is scrolled from its top, and a list that writes nothing
leaves UIKit's automatic effect. A route node that sets its own edge effect
stops this. Without a page viewport, put scrolling
content in a `scroll` or `list` with
`flex=1 min-height=0` right after its `header`. Use an outer `scroll` when a
document contains smaller scrollers, so content outside them remains reachable.

```text
column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
  header
    text "Inbox"
  scroll flex=1 min-height=0
    …
```

That scroller is the route's content scroller with nothing written: the first in the
route that scrolls vertically. On iOS it goes under the bar and collapses a large
title, which happens when it is the route's child right after its `header` (in a route
with no header, its first child); with content between them (a switcher, a filter, an
error line) the title keeps still and that content sits below the bar, large title
included. Under `viewport-fit="cover"` the scroller below that content still
runs under the tab bar and the home indicator, inset by them, while its top and
the title keep their places; a tap on the status bar, or on the selected
tab at its root, scrolls it to the top. A route with several scrollers names a
different one with `navigationScroll`, by its `id`. The compiler refuses a literal
name that no element of the route carries, or one whose element is a box that never
scrolls on y (`lower-route-scroll`).

For a route's bottom actions, put the scroller and then one toolbar row directly
in the route's column. Give the scroller the remaining space.

```text
column navigationKey=`${e.id}` position="absolute" inset=0
  scroll flex=1 min-height=0
    …
  row role="toolbar" toolbarPlacement="bottom"
    button press=reshape
      text "Reshape"
    spacer
    button press=openWidget
      text "Widget"
```

On iOS and iPadOS the source row leaves the page. Its buttons become the
route's native toolbar items and each spacer becomes a flexible space. The
toolbar follows the route through navigation. UIKit includes it in the safe
area, so the scroller's last row can scroll clear. Every other host lays out
each live row where the author put it.

On an iPhone, UIKit draws a navigation toolbar's buttons under the app's bottom
tab bar, which can cover them. Hide the tablist on the pushed route that owns the toolbar. For a
route named `detail`, give the existing tablist this display.

```text
row role="tablist"
  display=(top(nav).name == "detail" ? "none" : "flex")
```

For several toolbar routes, join their name checks with `or` in the same display.
UIKit keeps the tabs hidden if you push another screen from Detail. Pop back
past Detail to the tab root and the tabs return. At a tab root, put the actions
in the header or push the screen. This display applies on every host. Only
iPhone needs the adjustment for its bottom tab bar.

A bottom toolbar must be a direct child of the route's column. An app that
ships iOS can put only buttons and spacers in it. The compiler refuses two
unconditional bottom toolbar rows and warns when an unconditional sibling
follows a toolbar. If conditions or a loop emit several, UIKit uses the first
in document order, leaves all source rows out of the page and writes one
journal entry naming the route.

## Tabs and stacks

A tab keeps a pushed stack by default. Write `navigationSplit="split"`
on the first keyed route in the tabpanel to keep that route beside its detail.
On iOS and iPadOS, UIKit chooses the column arrangement at regular width (an
iPad, an open iPhone Duo, a large iPhone turned on its side) and collapses the
split to a stack at compact width. tvOS keeps the stack.
On a tab’s keyed route the value must be the literal `"split"`, `"none"` or a column
width such as `"280"`, or absent.
To offer both presentations, declare two tabs or two routes. An untabbed route
can also bind the value. A column width is a whole number of px from 1 to 999999 in digits with no leading zero (a bare number is written as its text first).
On iOS, a launch that opens at the manifest's `start_url` (no link or `launch=` named another place) shows the list when the split is
folded, even if `start_url` is a detail. Beside the list the detail is shown with its row selected.
UIKit keeps the tab bar and collapses the columns in a compact window.
It also works on an untabbed first route. UIKit chooses the column
width, including for a custom primary without a list.
An iPad outside a tab also splits a first route that holds a list whose rows push,
without `navigationSplit`. It keeps that stack pushed at every width when the list
is a grid of columns: `display="grid"` with two or more `grid-template-columns`
tracks, an `auto-fill` or `auto-fit` repeat, or `grid-auto-flow="column"` (or
`"column dense"`). A grouped list is never a grid of columns. To split a grid, write
`navigationSplit="split"` or a column width on its route.
Use `navigationSplit="none"` to keep a stack at every width. [Navigation stack](recipes/navigation-stack.md)

While nothing is selected, a split's detail pane shows the platform's empty state.
To show your own, write `navigationSplit="placeholder"` on a plain box (`box`,
`view`, `column` or `row`) that is the root route's own child (or a three-column
middle route's), not repeated by a `for` inside the route, not a popover and with
no `portal` other than `portal=""`. It shows only in that empty detail pane and
is laid out nowhere else. On the root route, it also asks for a two-column split
as `"split"` does, except in an iOS tab, which splits only by `"split"` or a
width on its first route. On a route the value is refused.

```text
column navigationSplit="placeholder" align-items="center" justify-content="center" gap=8 padding=32
  text "No Book Selected" role="heading" aria-level=2
  text "Add or choose a book" color="-exact-secondary-label"
```

For a third column, as in Mail, nest a route under an untabbed first route in
`routes` and write a literal `navigationSplit="split"` or a column width on both
routes. The first route may not bind `navigationPresentation` dynamically or to
`modal`, `popover` or `fullscreen`, and the nested route takes no
`navigationPresentation`. A wide window then shows the first route, the nested
route and its detail side by side on the Mac, the web, and iOS and iPadOS (UIKit's
`.tripleColumn`, which chooses which columns show and collapses them to one stack
at compact width). tvOS keeps the stack. On the Mac and the web, a route opened
over the first route without its own middle-column split shows beside the first
route alone; on iOS it fills the detail column and the middle column stays empty.
The nested route's `navigationSplit="placeholder"` box fills the empty detail. On
the web, three columns need a window 840 px or wider, not across a fold, and a
stack at least both leading widths (`320` px each for `"split"`) plus 320 px wide.
Otherwise an open detail shows beside the nested route across a fold, or at 840 px
or wider when the nested route's width plus 320 px fits, and one stack shows
otherwise; with no detail open, the first route shows beside the nested route
across a fold or at 840 px or wider, and one stack shows otherwise.

On the web, across two viewport segments side by side, a stack that splits shows its list
in the segment at the route's inline start and its detail in the other, whatever the
window's width or a `navigationSplit` width. The band between the segments holds neither
column. A stack that does not cover both segments, such as one beside a rail, keeps the
wide-window rule.

On the web, a fold moves the columns to it and back on UIKit's spring, as UIKit moves its own, and the detail
scrolls the page beside its list. Write `-exact-layout-transition="0s"` on the route that asks for the split to
place the columns at once, or a curve to move them on it.

On iOS, `overflow="auto"` or `"scroll"` on the navigation root keeps the native
container inside that scroller, sized to the root's box. Otherwise the native
container fills the session view.

Tabs with a stack each have one layout that works on web, macOS and iOS
([the tabs fixture](../contract/corpus/tabs.contract), driven by
`host/web-js/conformance/tabs.steps`):

```text
main navigationKey=`${top(nav).id}` navigationBack="close" navigate=follow display="flex" flex-direction="column" height="100%"
  column flex=1 min-height=0 position="relative"
    for t in nav.tabs key=t.name
      column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
        for e in t.stack key=e.id
          column navigationKey=`${e.id}` navigationScroll=`content-${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
            header
              if e.name == "item"
                button id="close" press=back
                  text "Home"
              text e.name role="heading" aria-level=(e.name == "item" ? 2 : 1)
            scroll id=`content-${e.id}` flex=1 min-height=0
              …
  row role="tablist" display=(top(nav).name == "full" ? "none" : "flex")
    button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home")
      image "symbol:home"
      text "Home"
  if toast != ""
    button position="absolute" … // a root overlay: after the tablist, over everything
```

- A tab is built the first time it is selected, as UIKit and SwiftUI load a tab: until
  then its panel is empty (`unopened` in `tree`), and the components in it have no
  state yet. Once built it stays, with its stack, drafts and scroll. Resources and tasks
  are the root component's and run whichever tab shows. A drive or a test taps a tab
  before it reads or presses anything inside it; a target in an unopened tab is
  refused with the tap that opens it (LLP 1075.003 §9.14).
- On Android, when no dismissible layer, authored Back control, pushed route or
  Android TV Escape shortcut takes system Back, Back at the root of another `routes`
  tab returns to the first declared tab with its retained stack intact (LLP 1115.001 D6).
  The navigation root's `navigate` receives the first tab's retained top URL (or its
  root URL if unopened), and assigning `go(nav, url)` with that URL commits the first
  tab's selection even if both stacks hold the same URL (while `go` keeps its ordinary
  value in expressions); without a `navigate` handler, the runner applies `select`
  directly. Hand-built tabs with no `routes` tabs, and the first tab's root, stay
  unchanged.
- Each route starts with a `header` (its heading, and on a pushed route the
  `id="close"` control), which iOS makes the navigation bar. Leave the tablist's and the
  routes' backgrounds, heights and colours unsaid: the platform draws the bars and the
  page. For an authored design, put `appearance="none"` on the `header` or root
  `tablist` to keep that bar's layout, colours and type on iOS too. A header
  button with `appearance="none"` stays authored in place while the rest
  of the header still projects. A title button keeps its contents; an authored Back
  replaces UIKit’s Back. Search or a header tablist can opt out on that element
  or on a box around it (a tab button alone does not opt its parent out of
  segments). One that opts out stays in the page and takes no place in the bar:
  the next search field (on iOS) or tablist (on iOS and tvOS) that does not opt
  out is the bar's. Tabs retain their
  panels and stacks; other styling alone does not opt a header out. The `opacity`
  of the header's heading, a box around it, its avatar or its subtitle (written,
  bound, transitioned or driven by a scroll timeline) shows on the bar's title
  without dimming the bar's buttons; the `header`'s own `opacity` does not dim the
  bar. On iOS 26 and
  later neighbouring bar items share one glass capsule, as UIKit groups them;
  `buttonStyle="glass"` on a header button gives that item a capsule of its own
  (`sharesBackground = false`).
- A header `button` (or `link`) is UIKit's own bar item (LLP 1141.004 D1). It holds one
  symbol, one text or both, directly or inside plain boxes that write only size and
  layout. The parts can write where they sit. The symbol is the item's image. Without
  an image, the text is its title in the bar's type. With both, UIKit draws only the
  image and the text supplies the spoken name. VoiceOver uses the button's own name or
  names it from its content, including a symbol's `aria-label` or `alt` and a badge
  picture's `alt`. A symbol button may also hold one badge as a direct child, a
  filled box that is empty (a dot) or holds one text (a count). The box writes its fill,
  `color`, corners, size, position and layout. Its text writes `color`, `font-size` and
  `font-weight`. When size is unsaid and corners are unsaid or full-round for the
  platform's indicator, iOS 26 and later draws `UIBarButtonItem.badge` with the box's
  fill and the text's `color` (falling back to the box's `color` when the text writes
  none), and earlier iOS versions composite an 8 pt dot or 14 pt pill onto the symbol.
  When `width`, `height`, `min-*`, `max-*`, `aspect-ratio`, or a non-round
  `border-radius` is declared, iOS paints the badge at the displayed item's frame over
  UIKit's symbol, title, and glass (clipped to the displayed bar or toolbar band).
  Percentage dimensions resolve against the unbadged item's displayed width and height,
  intrinsic keywords (`min-content`, `max-content`, `fit-content`) resolve against the
  badge's content, and `box-sizing` determines whether padding adds to definite sizes. A painted count is exposed
  through `accessibilityValue` (or appended to `accessibilityLabel` when `aria-pressed`
  owns the value) unless the button's accessible name already comes from its content or
  the badge's box or text is `aria-hidden`. Header bars require a symbol beside the
  badge. On iOS `aria-pressed` on the button gives
  its item the toggle button trait and the accessibility value 1 (true), 0 (false)
  or 2 (mixed). It never selects the item, so the bar draws no selected capsule. Write the item's colour on the
  button (`color`, the item's tint), and on a native button its `font-size` or
  `font-weight` (`buttonStyle="glass" font-size=12` is a small "● Clock" chip, its glass
  fitting the words). The button's own fill, border and padding give way to the bar's
  glass. A button whose one child is a filled box holding a text with words, one symbol
  or one picture (an avatar, a badge) is UIKit's item too, drawn from the box without the
  capsule. The box writes its fill, corner radii, size and layout. If separate choices
  show both a picture and initials, the loaded picture wins. Text takes
  `font-size` and `font-weight`, and text and symbols take `color`. On a button that says
  `backgroundMaterial="glass"` (or `"glass-clear"`) the
  badge sits in a glass capsule of its own. A picture (`image url`, an avatar's photo)
  fills the box by its `object-fit`, clipped to its corners; until it loads the face is
  the box's fill. Leave the font unsaid for an ordinary Edit or Done.
  On iOS, macOS and Android, a header `button` or `link` that `visibility` hides whole is no bar item and keeps no room
  in the bar, though its box stays in the page. A descendant that computes `visible` still
  shows it. The platform's own Back is not affected, and a readout keeps its room.
  A header `button` with no `press` is a bar item when its `commandfor` and `command`
  open what they name: a popover, or a dialog shown by `show-modal`. A tap on the item
  runs the command.
- A readout (`role="status"`) of words, symbols, dots and one `progress` is an item
  on its side of the heading: its own views in a custom view,
  laid out as written and following the state in place, so its `progress` turns there
  (LLP 1141.004 D3). It sits on the bar with no glass; `backgroundMaterial` written on it
  is drawn as its own. VoiceOver speaks a change of it, its texts are never the subtitle,
  and where the bar is too narrow UIKit's "⋯" menu lists it by its accessible name,
  dimmed (give it an `aria-label`). (A `button disabled=true` is a dimmed bar item,
  UIKit's disabled one, which VoiceOver reads as a button that cannot be pressed, not as
  a status.) The compiler refuses a button in a readout or a text that presses or
  follows a link, itself or in a run. A row after the heading that is a symbol and
  words is the subtitle; one that changes says `role="status"` to be a readout.
- **The iOS bar holds a closed set, and the compiler refuses the rest.** In an app that
  ships iOS, a route's `header` that is the bar holds its heading and uses the first text
  with words after it inside the title's group as the subtitle. The group is the
  pressable around the heading, else the outermost box around it holding no button,
  readout, search field or tablist, else the header. A line of symbols and words
  can also be the subtitle inside that group. The compiler refuses a text with words
  after the heading and outside that group, or warns when a wider box around the
  heading still holds it.
  A subtitle that presses or follows a link, itself or in a run, is refused.
  The bar also holds an avatar before an inline heading
  (`aria-level=2`) in a wrapper box around the heading (UIKit's public
  `UINavigationItem` API has no picture beside an expanded `aria-level=1` large title —
  put a brand mark below the `header` in the scrollable page
  head, or an account avatar in a trailing badge button); buttons, links and badges as above;
  readouts; one search field; and one tablist of titled tabs. A wrapper box that draws
  glass (`backgroundMaterial="glass"`) is the title's own capsule: the bar draws that
  surface around the heading, with a sized symbol image before it as the mark. Plain boxes
  around them, or empty between them, lay them out. Anything else (a spinner or a picture beside the
  heading, a second text with words, a switch, a pressed row of more than words, a
  button with a dot beside its label or a coloured text, a button inside a readout)
  fails the build (`lower-header-item`), and the error names the repair: make it one of those, move it
  below the `header` into the route's content, or say `navigationBar="none"` on the
  route's element and draw the header yourself. The compiler reads each arm of an `if`
  or a `match` as if taken, so a branch does not get past it. An app that does not ship
  iOS, a watch entry (`app.json` `watch`), a terminal entry, and a header that is not
  the bar (no heading, two headings, `appearance="none"` on it), draw the header as
  written. What the compiler cannot see (a value computed as the app runs) iOS keeps
  out of the bar.
- On the other targets:
  - **Android's top app bar and tvOS's bar leave out a readout**, and Android also leaves
    out the title's avatar, glyph-line subtitles and tap on the title (plain-text subtitles
    after the heading project into Material's small top app bar, LLP 1115.001 D11).
    Projected bars own their container height on every projecting host (UIKit's bar on iOS,
    AppKit's toolbar and 48 pt sheet title row on macOS, and Material 3's 64 dp small app
    bar expanding with `font_scale` on Android pushed and `modal` sheet routes) and ignore
    `height` or `min-height` written on `header`. When a route needs a specific authored bar
    height (such as a 56 dp compact sheet toolbar), set `navigationBar="none"` on the route
    or `appearance="none"` on `header` and size it in flow (for example `min-height=56`, so
    large text still grows the header while keeping the sheet's native container, scrim,
    detents, drag gestures and TalkBack pane title).
    On Android, a text button's accent ink, or a destructive button's error ink, on an authored
    bar background that reads below 4.5:1 (3:1 for a destructive symbol) takes the other scheme's role, and if that is
    still below, a readable tone of the same hue. A `color` written on the button still wins.
    The Mac's toolbar takes a header only when it has a place for every part: the heading, the first text
    after it (in a box or not) as the window's subtitle, buttons whose face is words,
    symbols, dots and at most one picture, readouts of words, symbols and dots, one
    search field and a tablist of two or more tabs that each show a title alone.
    Anything else (a readout holding a spinner, a pressable title, a tablist of one tab,
    a second search field, a search field or tablist that writes `appearance="none"` or
    sits in a box that does) sends the whole header to the page. For the targets your app
    ships, the compiler names each readout Android or tvOS leaves out and the first part
    the Mac has no place for, once a header (`header-item-left-out`, information); it
    does not name the title's own parts, and where an `if` or a `match` decides which
    text is the subtitle or which search field is the second, it gives it the benefit.
    The web and desktop Linux draw the header as written. To show something on every
    target, put it below the `header`, in the route's content.
  - **A readout's automatic size is held to a third of the bar's width and 44 points of
    height**, and UIKit shrinks or hides the title before the items; a `width`, `height`
    or minimum you write wins, and the item takes that size. A trailing or bottom
    `margin` on it is not kept; use `padding`.
  - **Inside the heading's own box only the title shows**: the rest is hidden
    (`lower-header-unplaced`), except a symbol image the title draws beside its text
    ([above](#bar-buttons-glass-and-the-search-field)). Put an item outside that box.
  - **On iOS, leave a readout's type and colour unsaid for the bar's own**: a bar button
    title's size and weight, the label colour, and UIKit's grey spinner. It grows with the
    text size only as far as the bar's own titles do; at the accessibility sizes a long
    press shows it larger. Write `color="-exact-secondary-label"` for a quiet label. What
    you write on the readout or inside it wins as written; a `color`, `color-scheme`,
    font, spacing or case on the `header` or the page does not reach it. A `rem` or a
    text style there follows the root font size, so it grows with the person's text size
    or your `setRootFontSize`; `min(-exact-footnote, 20px)` holds one near the bar's size
    if you want that.

  ```
  header display="flex" align-items="center"
    button id="back" press=back
      text "Settings"
    text "Activity Log" role="heading" aria-level=2
    row role="status" aria-label=(live ? "Clock, receiving" : "Clock") display="flex" align-items="center" gap=6
      column width=7 height=7 border-radius=3.5 background-color=(live ? "c.cyan" : "c.dim")
      text "Clock" font-family="Menlo" font-size=12 color=(live ? "c.cyan" : "c.dim")
    if refreshing
      row role="status" aria-label="Getting latest status" align-items="center" gap=6
        progress
        text "Updating" color="-exact-secondary-label"
  ```
- Each tab names its panel with `aria-controls`; the panels are the stacks, and every
  tab's stack stays mounted, so a pushed screen, a draft and a scroll offset survive
  a visit to another tab. A tab is `select(nav, name)`; selecting the shown tab
  again pops it to its first visit. A sheet is a route of the tab's stack, rendered in the
  panel's `for e in t.stack` like the others, and is presented over the tabs; with
  tabs the root's own children are no routes, and one with a `navigationKey` is refused.
- On iOS the panels become a `UITabBarController`: a tab of one symbol over its label
  is its bar item, a filled box holding a text is the item's badge (the tab stays the
  platform's tab; the web draws the box as a badge on the symbol), and the
  tablist's `accent-color` (inherited, as in CSS) tints the selected item; a tab whose
  symbol has a `.fill` form shows that form, selected or not; a bundled raster
  (`image "assets/…"`) may name `selected-image="assets/…"`, the picture the bar draws
  while its tab is selected, so UIKit's Liquid Glass selection cross-fades between an
  outline and a filled form instead of tinting one picture (UIKit's `UITab.selectedImage`
  is iOS and tvOS 26.1 and later, so on iOS 18–26.0 a bar built from `UITab`s — an
  iPad's, or an iPhone's with a search tab — draws only the unselected raster). A tab
  with no text whose one image is a symbol or a local raster (bundled or `app:/`),
  named by `aria-label`, draws its glyph with no title, and VoiceOver speaks the label;
  where the glyph fails to load, or the tabs show as a sidebar, the label is drawn
  instead. A local raster icon takes the bar's tint unless the image sets
  `-exact-symbol-rendering="multicolor"`, which keeps its own colours. The unselected
  colour, the label's font and the badge's colour and size are UIKit's, and nothing
  authored reaches them. `tap tab-…` works on every host. An app's `bun exact.mjs agent ios` and `test ios` drive what a
  person sees (`--chrome platform`; `--chrome agent` paints the authored tablist and
  header instead, as `scripts/agent.mjs` does by default): UIKit's tab bar, navigation bars and sheets show,
  `screenshot "file" window` draws them (`display` reads the simulator's screen as it
  is, a system alert over the app included), and a tap naming a tab or a header control
  presses it through its bar (`native: "tab-bar-item"`, `"bar-button-item"`). The
  bars' own motion runs on real time (`clock +300 real` before a screenshot).
  The software keyboard belongs to the system and is outside the app's drawing.
- On the Mac a root tablist placed as above (the root column's last child) is the
  window's sidebar: AppKit's source list, one row a tab, with its button in the
  toolbar and View ▸ Show Sidebar. Under the agent on `macos` the authored tablist
  paints (on iOS only when `scripts/agent.mjs` runs alone: `exact.mjs` shows UIKit's
  bars); `--chrome platform` on `macos` shows the sidebar, and a tap naming a tab
  presses its row (`native: "sidebar-row"`).
- For a footer pinned below the scrolling tabs, put the root tablist and a `footer`
  together as the only children of a `nav` directly inside the navigation root. The Mac,
  iPadOS 18 and later, and the wide web layout show the footer in the sidebar. It can
  contain an account button or other controls. The bottom bar hides the footer on iPhone,
  Android and the narrow web layout. An app-drawn tablist keeps its footer in the page.
- On an iPad (iPadOS 18 and later) the same root tablist, placed as above, is UIKit's
  sidebar-adaptable tab bar (`UITabBarController.mode = .tabSidebar`): a sidebar of the
  tabs where the window is regular-width and wide enough (an iPad in landscape), the
  floating tab bar with its sidebar button otherwise, and the bottom tab bar in a compact
  width. UIKit switches between them as the window changes; the routes clear the
  sidebar as they clear any bar, so their content is laid out beside it. A tablist the
  author places elsewhere, or draws (`appearance="none"`), stays a tab bar, and so,
  for now, does a bar of six or more tabs. A root tablist with `appearance="none"` and six or
  more tabs is hosted without `UITabBarController`, so iOS shows no More tab with its Back and
  Edit buttons. Every tab shows directly and keeps its pushed stack.
- **The search tab**: the root tab that says `rel="search"` (HTML's link type for "an
  interface for searching"; keep `role="tab"`) is the app's search tab, and is written
  last. On iOS 18 and later, in a bar of five tabs or fewer, it is a `UISearchTab` with
  the tab's own symbol and label (none: UIKit's magnifying glass and "Search"); the first `input type="search"` in its
  root route's header is its field, which UIKit moves into the bar when the tab is
  selected. On iOS 26 and later, `autofocus` on that field is
  `automaticallyActivatesSearch`, which opens the field on every selection. Where the
  tab is drawn is UIKit's default: iOS 26 sets it apart at the trailing end of the bar,
  with a field or without; iOS 27 and later set it apart with `autofocus`, and draw it
  among the others without it or with no field (the HIG's standard search tab, over a
  landing page). An app that wants it apart on iOS 27 with no field names it in
  `prominentTabIdentifier` from its `tabs` hatch, once, and never clears it (`contract
  vocab search`); a hatch runs after first pixel, so at a cold launch the bar's first
  frame can show the tab among the others. The web, the Mac's sidebar, Android and the
  other hosts keep it where it is written. A header field on a list is that list's
  filter; a search tab searches the app. `contract vocab search` has the details;
  Expo's `role="search"` trigger and SwiftUI's `Tab(role: .search)` are `rel="search"`.
- **Tab sidebar controls on iOS and iPadOS** (LLP 1123 D15): on the navigation root's
  `role="tablist"`, `navigationSidebarHidden` (`"true" | "false"`; unset lets UIKit and
  the person decide), `navigationSidebarPlacement` (`"automatic" | "sidebar" | "tab-bar"`,
  iOS 27), and `navigationSidebarLayout` (`"automatic" | "overlap" | "tile"`, iOS 18+)
  map to `UITabBarController.sidebar`'s `isHidden`, `preferredPlacement`, and
  `preferredLayout`. Exact owns each property only while set and restores the platform
  default when it is removed.
- **Split view controls on iOS and iPadOS** (LLP 1123 D15): on a route that projects a
  split view, `navigationPrimaryColumnWidth`, `navigationSupplementaryColumnWidth`, and
  `navigationInspectorWidth` (`<length> | <percentage> | "auto"`; setting a length resets
  the fraction and setting a percentage resets the absolute width, using
  `UISplitViewController.automaticDimension`), their `*MinWidth` / `*MaxWidth` twins
  (`<length> | "auto"`), `navigationSplitDisplayMode` (`"automatic" | "secondary-only" |
  "one-beside-secondary" | "one-over-secondary" | "two-beside-secondary" |
  "two-over-secondary" | "two-displace-secondary"`), and `navigationSplitBehavior`
  (`"automatic" | "tile" | "overlay" | "displace"`) map directly to `UISplitViewController`
  properties and restore UIKit defaults when removed. Inspector width properties require
  iOS 26+.
- **A mini player above the tab bar** (docs/recipes/mini-player.md):
  `navigationTabAccessory="now-playing"` on the root tablist names an element, written
  after every tab panel the tablist links (usually just before the tablist), that iOS 26
  and later show as UIKit's tab bar accessory (`bottomAccessory`): a glass capsule on
  every tab, on an iPhone above the bar and in the bar's place while it hides, on
  an iPad at the bottom of the page. UIKit places and sizes it (48 points high on an
  iPhone 18 Pro with iOS 27), the element's box is UIKit's whatever `height` it says,
  and the routes clear it. Show and remove it with `if` or `display`. The web, the Mac
  and Android lay the element out where CSS puts it, above the tab strip; iOS 17 to 25,
  which have no accessory, leave it there, hidden under the shown tab bar. Where the
  compiler can prove it, a literal id that names nothing, or an element inside the
  tablist, a tab panel, a route, a `list`, a popover or a `dialog`, a run of text or a
  part of an `svg` or a `select`, is refused (`lower-tab-accessory`, for example
  "`navigationTabAccessory="player"` names an element inside a tab panel, but the tab
  bar's accessory is shared by every tab"); its message says what to change. On the
  live tree, where the compiler cannot tell (an element written before a panel the
  tablist links, in the `footer` the sidebar shows, or a radio or a tab of its group), a
  development build on iOS 26 and later writes the reason to `logs` while Exact's own
  tab container shows the tabs. To see it, drive iOS with `--chrome platform`.
- **A row of your own above the tab bar**: a row written between the panels and the root
  tablist that the tablist does not name keeps its own box and look, and on iOS and
  Android sits on the shown tab bar (Android's Material navigation bar) where the web
  puts it above the tab strip, with the routes' content ending at its top. On an iPhone
  with iOS 26 or later the row sits above the tab bar accessory too, above the bar and
  in the bar's place while the bar hides; on Android the tab bar accessory stays in the
  page and follows the same rule. Write the tablist in flow at the end of a full-height
  flex column (`height="100%"`) whose child holding the panels grows (`flex=1`), and the
  row in that column between the two, or after the panels inside that child where it is
  itself such a column. Elsewhere, such as a column beside the tablist, a tablist placed
  with `position="absolute"` or moved first with `order`, iOS and Android leave the row
  under the shown bar (LLP 1083.000 D4).
- A tab bar that minimizes as content scrolls (`tabBarMinimizeBehavior`) is not a
  Contract word: unsaid, the bar is UIKit's default, and an app that wants it sets it
  from the `tabs` hatch, which hands it the `UITabBarController` (docs/reference.md,
  "Access hatches"). The routes follow the safe area a minimizing bar changes, and an
  accessory goes inline beside the minimized bar. The hatch owns `bottomAccessory`
  while Exact shows no accessory.
- A row written above the routes in the navigation root (an app's header over its tabs)
  shows on iOS as on the web: it paints over the native container, its content clears the
  status bar, and UIKit lays the navigation bar out below the row.
- A box written beside the routes in the navigation root (a column the routes are offset
  past) shows on iOS as on the web: the native container that stands for the routes
  paints under a child no route's box meets, and UIKit lays the navigation bar's title
  and buttons out past such a column. For a sidebar of sections beside the content,
  prefer the root tablist above, which an iPad shows as its sidebar.
- On the Mac a route's `header` is the window's title bar and toolbar: its heading the
  window's title (under a `head title`, over the app's name; there is no large title),
  the first text after the heading the window's subtitle, its buttons toolbar items, a
  button whose `popovertarget` is a menu a menu item, a tablist of text tabs the
  centred segments, its `input type="search"` the toolbar's search field, and the
  `id="back"` control the bar's own Back, which is the back/forward pair where the
  navigation root offers Forward (its `navigationHistory`, both when it says nothing).
  In an app whose route table declares one location besides `notfound`, the toolbar
  shows no Back until a route is pushed (the app's one location with another query,
  or a location nothing matches), and a route with no header has no toolbar until
  then. An app with more routes keeps Back at its root, disabled. When the root's
  `navigationHistory` withholds Back and offers no Forward with a location ahead, the
  stack installs no toolbar of its own and a header's toolbar has no Back. A toolbar the
  stack already holds stays in the window without Back, except that under a presented
  route (`modal`, `popover` or `fullscreen`), an existing Back slot stays while Forward
  is offered.
  A header holding anything else (a picture, a text before the heading or a second one
  after the subtitle, a pressable title, a button holding a spinner or a second picture) stays in the page as
  written, whole, and `logs` says what it was. Under the agent
  the authored header paints; `--chrome platform` on `macos` shows the bar, `tap` and
  `type` naming a header's button, tab or search input go through it
  (`native: "NSToolbarItem"`), and `state window.toolbar.header` names its title, its
  items by test id and which are in the overflow menu. Its search field arrives with
  AppKit's own animation (`clock +1200 real` before a screenshot). In a list beside its
  detail the window's title and subtitle are the detail's, as in System Settings, and
  the list's heading stays over its rows; beside a sidebar (three columns) the list's
  heading is the title and the detail's stays in its pane, as in Mail.
- In the Mac's list column, a sectioned list uses an inset AppKit table.
  Each section header is a group row. A link in the section body selects its
  row and opens the detail. The footer has no table row. When a virtualized
  list repeats sections, AppKit can address every row while Exact keeps a
  window of sections mounted.
- On the Mac a window toolbar the app declares (`row role="toolbar"
  toolbarPlacement="window"` of action buttons and at most one heading) has Customize
  Toolbar when every button in it has an `id` of its own: the ids are the items'
  identities, the written order the default, and AppKit keeps the person's arrangement
  across launches and in every window. A button hidden there keeps its place, hidden.
  A route's `header` is not customizable: its buttons change with the route, as a
  hand-built window's that changes with its content are.
- Hide the tab bar on a route with `display="none"` on the tablist. Never remove the
  tablist with `if`: without it the root has no tabs and the panels' routes are
  found by no host. On an iPad the hidden tablist still becomes UIKit's tab sidebar in
  a regular width (`UITabBarController.Mode.tabSidebar`), since `setTabBarHidden`
  hides only the bar: add `navigationSidebarHidden="true"` to hide the sidebar too, or
  write `appearance="none"` on a tablist the app draws itself.
- Root children after the panels box (a toast, a timer strip, a full-screen menu) paint
  over the routes and the native bars on every host, as later siblings do in CSS.
- A modal route (`navigationPresentation="modal"`) is opaque: its unsaid
  `background-color` is `-exact-background` (the grouped one when it scrolls a grouped
  list), so the route under it, dimmed, never shows through; write one to say another.
  On iOS that unsaid ground is the sheet's: below its large detent the sheet is
  UIKit's glass, as a hand-built one is, and at the large detent the system
  background. A `background-color="transparent"` is clear at every detent.
  Its corners are UIKit's: on iOS 26 and later a large sheet is rounded like the
  display and inset from the bottom edge, as Apple's own are. A `border-radius` on the
  route is the sheet's corner radius (its top-left one; `preferredCornerRadius`), which
  also seats a large sheet flat on the bottom edge.
  A modal route opened over a sheet (a confirmation over a dialog)
  is a sheet over that sheet, on iOS presented from it; Back returns to the sheet
  under it, and popping both closes both. An ordinary route pushed while a sheet
  is on top is shown inside that sheet, which keeps its detents (on iOS and macOS
  in its own navigation stack, on the web and Android in the sheet's box, on
  desktop Linux in the box the sheet's route was laid out in); Back returns to
  the route before it in the sheet, and on iOS and Android dismissing the sheet
  closes them all. Over a `fullscreen` route a push is a page of its own. On the
  painted hosts (Linux, Windows, Android) a modal or `fullscreen` route, or a route
  pushed inside a sheet, makes the root's tab bar inert, as it is on the web: a press
  cannot choose another tab and the bar is no Tab stop until the
  route is dismissed. On Android a
  modal route is Material's bottom sheet at its detents, over a scrim, dragged
  between them or down to dismiss; pushes and pops cross on Material's shared
  axis, a switch between top-level stacks fades through (the leaving screen
  fades out, then the arriving one fades in while it scales from 92% to
  100%; one that involves a sheet, or runs under reduced motion,
  cuts), and Back is previewed from Android 14 (`host/android/README.md`, "Sheets
  and route motion"). Both move on the agent's clock there: `clock settle` before
  reading where a sheet or a route is. Under the agent's frozen timing (the
  default) on iOS, a `tap`, `back` or `type` that opens or closes a sheet, or pushes
  or pops a route, waits up to two seconds for UIKit to finish it, its answer's
  `then` included. A reply with `settled: false, reason: "transition"` says the
  transition had not ended, or Exact had not followed it yet. `--timing platform`
  leaves that to `clock settle`. Use `text role="heading" aria-level=2` in the
  route's `header` for a title that stays inline as the sheet scrolls.
- On iOS, point-valued `width` and `height` on a `navigationPresentation="popover"`
  route request UIKit's presentation size. Exact lays out the route in the space
  UIKit grants inside the popover's safe area. Use `scroll flex=1 min-height=0`
  beneath the header when the content can be taller than that space.
- A full-screen route (`navigationPresentation="fullscreen"`) that paints nothing
  stands on the platform's background. One whose author wrote a `background-color`
  (`transparent` included) or a `background-image` stands on nothing else: the page it
  covers stays under it, inert, and shows through where its background is translucent
  or while it fades out, as in CSS (a photo viewer's black fading to the chat it came
  from). On the Mac, in a window with a sidebar, a list beside its detail or an
  inspector, it covers them all: its box is the window's content, the viewport `vw`
  reads. Escape and Command-period go back from it unless it says `closedby="none"`,
  and the focus returns to what held it before it opened. Beside a sidebar the
  driver's `screenshot` starts at the page's edge and says how much lies left of it
  (`notShown.leftClippedPoints`), `layout` gives the route a negative `x`, and
  `screenshot <png> window` shows the whole window.
- A sheet's heights are `navigationDetent`, space-separated words: `large`,
  `medium`, a point height, a percentage of the sheet's maximum height (`"45%"`,
  for example, which must be above 0% and at most 100%) or
  `fit-content` (the route's content height; a menu or
  a short dialog), which goes alone, as `"fit-content large"`, or last after
  ascending stops below `large` as a content-height ceiling (e.g.
  `"medium fit-content"`, `"50% fit-content"`, `"300 fit-content"`: preceding
  stops at or above content height are omitted, so short content opens fitted
  and tall content opens at the preceding stop and expands to content height
  within the available screen). Write a share of
  the screen as a percentage, never points computed from a measure. Heights go
  shortest to tallest on every screen, as UIKit takes them: before `large`, which
  goes last, use one kind (points, or percentages with `medium` as half), each
  taller than the one before; `"300 45%"` crosses on a small screen. `"100%"` is
  `large`, and a point height a screen's maximum reaches, with a taller detent after
  it, is left out there. A percentage, like a point height, leaves out the bottom
  safe area, which UIKit adds below. A literal with
  another word or order is refused; a bound one iOS cannot use is journaled (`logs`)
  with the route, and the sheet keeps its other detents or opens `large`.
  `fit-content` measures the route laid out alone, its
  height left to its children, so nothing sized from the sheet counts; on iOS every
  viewport unit (`vw`, `vh`, `vmin`, `vmax`, and kin) is the window's in every sheet, never the
  sheet's, so `min-height: 100vh` opens the sheet at its maximum. A scrolling
  route is measured the same way; its rows can keep the default `flex-shrink: 1`.
  The route does not pad `env(safe-area-inset-bottom)`: UIKit adds that band
  below the detent.
  iOS sizes a sheet, and so does the web on a window narrower than 840 px: it opens
  at the same height, its foot on the window's, and stays there (no grabber, no
  drag between heights), with the bottom safe area below, and a route pushed inside
  it stays in it at that height. There it is the tallest sheet in a window under 480 px tall
  (UIKit's compact height) and on a touch screen while a text field in it has the
  focus, as UIKit raises one over the keyboard; a wider window draws the card. macOS
  and Linux ignore the detent (LLP 1075.003 §9.11, LLP 1115.000 D4.8).
- A sheet's sizing is its route's `navigationSizing`: `automatic`, the
  default, the platform's own sheet (UIKit's `.automatic`, SwiftUI's
  `.presentationSizing(.automatic)`), a form sheet centred at a standard size on
  iPadOS 18 and later and a page sheet before; `page`, the window's full width, for
  content that needs the room (a camera, an editor); `form`, a form sheet on every
  version; `fitted`, which fits the sheet's height to its content (sharing
  `fit-content`'s transaction across iOS, painted hosts and narrow web windows and
  refusing explicit `navigationDetent` stops). On an iPhone `automatic`, `page`
  and `form` are the same full-width sheet. It is read as the sheet is presented.
- A sheet route's `navigationUndimmedDetent` names the tallest of its
  `navigationDetent` words at which the sheet dims nothing. At or below it the
  screen under the sheet stays live (touches, accessibility, reads), as a map under
  a search sheet does, and the sheet is no modal dialog:
  `navigationDetent="medium large" navigationUndimmedDetent="medium"` is modal
  only at `large`. A word that is none of the sheet's heights is refused. Unsaid,
  every height dims. iOS only (UIKit's `largestUndimmedDetentIdentifier`).
- A sheet opens at its first height, the shortest, as UIKit opens one, unless the
  route says `navigationInitialDetent`, one of its `navigationDetent` words:
  `navigationDetent="medium large" navigationInitialDetent="large"` opens tall with a
  half-height stop (React Navigation's `sheetInitialDetentIndex`). It is read when
  the detents are set, so changing it alone does not move an open sheet.
- A route holds its sheet at one of its `navigationDetent` words with
  `navigationSelectedDetent`. The sheet moves there whenever the value changes, and
  between changes the person drags it where they like:
  `navigationDetent="medium large" navigationSelectedDetent=(expanded ? "large" : "medium")`.
  Unsaid, the sheet opens at `navigationInitialDetent` or its first height. iOS only.
- `navigationEdgeAttachedInCompactHeight="true"` makes a sheet rest on the screen's
  bottom edge in a short window, such as an iPhone's in landscape. `"false"`, the default,
  is the platform's: the sheet covers the short window's height.
  `navigationScrollExpands="true"` makes scrolling the sheet's content at its top grow
  the sheet to its next height; `"false"` keeps its height. Unsaid, the platform's: it
  grows on a sheet with several detents. Both are iOS only.
- A sheet's grabber is the platform's unless the route says `navigationGrabber`:
  iOS draws one on a sheet with several detents, which it resizes, and none on a
  sheet of one height; `"visible"` or `"hidden"` says otherwise (UIKit's
  `prefersGrabberVisible`). Draw no grabber of your own. An Android sheet draws
  its grabber unless the route says `navigationGrabber="hidden"`, which also
  removes the room the grabber takes at the sheet's top.
- On iOS a route sets its controller's allocation and vertical bar with four
  attributes, which the build refuses anywhere but on a route.
  `navigationExtendedLayout` is `all` (the default), `none`, or the edges `top`,
  `left`, `bottom` and `right`, each once: the edges under whose translucent bars
  the route's view lies (UIKit's `edgesForExtendedLayout`).
  `navigationExtendsUnderOpaqueBars="true"` lets it lie under opaque bars too
  (`extendedLayoutIncludesOpaqueBars`; `"false"` is the default). On the iPhone
  Duo with iOS 27.1, `navigationVerticalBar` (`automatic`, the default, or
  `disabled`) says whether the route's bars may move into the vertical bar, and
  `navigationVerticalBarCompression` (`automatic`, `prefers-bar-items` or
  `prefers-tab-bar`) says which compresses first where the route's bar items and
  the tab bar share it.
- On Android, `navigationFullSizeContent="true"` on a `navigationPresentation="modal"`
  route lets a full-height sheet extend to the top of the screen behind the status bar
  (flushing unauthored top corners on full-width phones, offsetting the grabber and
  projected top bar by the status-bar overlap, supplying 1× safe-area clearance, and
  tracking status-bar icon polarity from the sheet's surface; LLP 1115.001 D10). Unset
  or `"false"` keeps the sheet below the status bar. UIKit sheets on iOS and modal
  sheets on the web ignore it. On macOS, a popover route's `navigationFullSizeContent`
  says whether its content runs under the popover's arrow. On the first route of the
  window's first root's selected stack, it says whether the window's content runs under
  the title bar and toolbar, and it wins over the window's own choice (full size under
  `viewport-fit=cover` or beside a sidebar). It is read only on a route, and takes
  `"true"` or `"false"`.
- Without tabs, the routes are the root's own children, laid out the same way.
- Tests reach a tab by `tap`, or deliver a location as `type <root> "/saved"` (LLP
  1038 D11), which calls the root's `navigate`. `back`, an operation and a test
  step, is the platform's Back on every host (LLP 1116.006 D4): an open dialog's
  cancel, else the top sheet dismissed, else the pushed route popped, as iOS's Back
  button, the browser's Back or ⌘[ goes — and on Android, at another declared tab's
  root, returning to the first declared tab with its stack intact; with nothing to go
  back from it fails. On
  the web `tap <root> history -1` is the browser's history alone (native hosts
  refuse it).

A `head` node supplies document metadata. The innermost active value wins for
each field. `head edited=dirty` marks a document with unsaved changes (the dot in
a Mac window's close button; nothing elsewhere). Before a window closes or the app
quits, every element with a `beforeunload` handler hears it, DOM's event: an action
that calls `preventDefault()` keeps the window open — the browser asks "Leave
site?", a Mac or Windows app asks its own question — and `close()` closes the window once
it is answered (studio diary R17). Any other element's `title` is HTML's tooltip. `scroll document` declares page scrolling; on the web it locks document scroll automatically behind an open modal `dialog`, `alertdialog` popover, `navigationPresentation="modal"` sheet, or `inert` subtree while keeping the reader's scroll position (do not toggle `scroll document=(not open)` to lock scrolling). Route `render`/`activate`
policy belongs to the site's renderer/build pipeline; follow
[the document fixture](../contract/corpus/document.contract) and
LLP 1048.003. Do not claim SEO,
streaming, or deployment correctness from a client-only screenshot.

## Head tags on the web

`app.json`'s `host.web.head` lists tags the web build writes into the `<head>` of every
document: the shell, each page rendered at build or per request, and the 404 page. It is
for what a site says once to the browser: an analytics script, a preconnect, site-wide
JSON-LD. A page's own title and metas stay its `head` element's.

```json
"host": { "web": { "head": [
  { "link": { "rel": "preconnect", "href": "https://www.google-analytics.com" } },
  { "script": { "async": true, "src": "https://www.googletagmanager.com/gtag/js?id=G-XXXXXXXXXX" } },
  { "script": { "text": "window.dataLayer = window.dataLayer || []; function gtag() { dataLayer.push(arguments); } gtag('js', new Date()); gtag('config', 'G-XXXXXXXXXX');" } },
  { "script": { "type": "application/ld+json", "text": { "@context": "https://schema.org", "@type": "WebSite", "name": "Sample", "url": "https://sample.example/" } } }
] } }
```

- An entry is one `script`, `link` or `meta`, whose value is its attributes: a string, or
  `true` for a bare one such as `async`. A script's `text` is its content; an object or a
  list is written as JSON, with `<!--`, and `</script` before whitespace, `/` or `>`,
  written `\u003C…`, which JSON reads alike. A `text` that is a string is written as it is,
  and one holding either sequence is refused, since the page's HTML parser reads it there:
  write `"\x3C!--"` or `'<' + '!--'` inside a string, or a space after `<` in code.
- The build refuses another tag, a malformed entry or attribute name, and what Exact
  writes or reads itself (the charset, the viewport, the `head` element's fields, the icon,
  manifest, theme colour and colour scheme, a `meta` named `exact-…`, a script or preload
  of its own `app.js`, `glue.js` or `app.wasm` however its URL is spelt, a link marked
  `data-wasm`, and a script or link of an `application/vnd.exact.…` type such as its
  checkpoint), naming the entry. A `rel` is read as its words, so `"shortcut icon"` is an icon.
- A script runs once per document. When the runtime changes the route in place, the tags
  stay and do not run again, so an analytics tag counts that change only if it watches the
  browser history. A link that loads a new document runs them again. A fragment-only link
  keeps the current document even while an `interaction` page waits for its runtime.
- A script does not write inside `#exact-root`: the runtime owns that tree, and the page's
  sheet keeps the rules there only for what Exact writes (LLP 1047.003 D1). What a script
  adds elsewhere, such as a banner on `body`, meets every rule of the sheet.
- The dev loop and `serve` send them too, so a tag there reports local visits. `serve` and a
  static host send no Content-Security-Policy, so the scripts run as on any page. The Rust
  render server (`<app>-render --serve`) sends one. It admits each inline script here by its
  hash and each script `src` by its origin; a JSON-LD block needs neither.
- What those scripts load or contact in turn is the app's to allow there, in
  `host.web.csp`. A list adds sources to Exact's for that directive. A string replaces
  Exact's value, and the word `exact` in it stands for Exact's sources. `false` sends no
  policy. `host.web.cspReportOnly` takes the same shape and is sent as
  `Content-Security-Policy-Report-Only`. Google's tag, for example, loads its script and
  sends its hits from other origins:

  ```json
  "host": { "web": { "csp": {
    "script-src": ["https://www.googletagmanager.com"],
    "connect-src": ["https://*.google-analytics.com", "https://*.analytics.google.com", "https://*.googletagmanager.com"]
  } } }
  ```

  A directive Exact does not write starts from the one CSP falls back to (`'self'`, through
  `default-src`), so a list never refuses what the page could load before. Directive names
  are lower case. The build refuses a `,`, a `;`, a line break, or a list item with a space
  in it, since each would end a source, a directive or the policy; the browser reads the rest.
- Two keywords do not add. Exact's `script-src` holds hashes, and beside a hash the browser
  ignores `'unsafe-inline'`; `'strict-dynamic'` makes it ignore `'self'` and every host
  source, so Exact's own `app.js` stops loading. Either goes in a string without `exact`
  (`"script-src": "'self' 'unsafe-inline' https://www.googletagmanager.com"`), which also
  admits Exact's inline scripts.
- A report-only policy reports to a `report-uri`. `report-to` needs a `Reporting-Endpoints`
  header, which the server does not send, so its reports reach only the console.
- A static host sends no CSP. A page that wants one there says it in `host.web.head` as
  `{"meta": {"http-equiv": "Content-Security-Policy", "content": "…"}}`, or the host sends
  it as a header. The runtime and the page module (`modules/web/index.js`) load from the
  page's origin and inject no inline script, so `script-src 'self'` admits them. The
  policy must still admit what the render server's does: `'unsafe-inline'` in
  `style-src` (without it the runtime's style sheets are refused and the app does not
  start), `data:` and `blob:` in `img-src`, and `'wasm-unsafe-eval'` in `script-src` when
  the page runs WebAssembly (a Rust data module, Markdown, text flow and motion do). A
  page rendered at build carries inline scripts, the one that activates it among them:
  under `script-src 'self'` add each one's hash, which the browser's refusal names
  (`'sha256-…'`), or the page stays as rendered.

A rendered page carries its view's title, and its description, robots, canonical, Open
Graph and Twitter tags, each of them marked `data-exact-head`. The runtime keeps the title
and the marked tags, in any order, as the view's while the page moves between routes. A server that
writes a view's crawler tags itself keeps the mark on each, and the view's `head` states
what the server serves, the title included (`if page.platform == "web"`, with `page` an
`exactPage()` resource, gives the web a title of its own). A tag without the mark is the
server's, and Exact never writes or removes it: where a server takes the mark off, the
runtime writes the view's tags beside the unmarked ones.

## Time, motion, graphics, and platform facts

Desktop stills use `@exact/screen-capture`. On macOS and Windows, pass the
`ScreenDetailed` from window management as `screen` and optionally a
display-local CSS `rect`, or pass the session handle from `getWindowAtPoint`
or `getFrontmostWindow` as `window`, pass `point` to map a desktop CSS click
into the saved image's pixels across mixed-scale displays, and use
`cursor="always"` to include the pointer.
See the [guide-step recipe](recipes/screen-capture.md).

`clip-path` clips a box and its contents. Use `polygon(0% 25%, 100% 0%, 50% 100%)`
for an outline that follows the box's size, or `inset(4px round 8px)` for an
inset with rounded corners. Coordinates and radii take `px`, `%`, or unitless
zero. Insets take one to four edges; `round` takes one to four radii and an
optional `/` followed by vertical radii. `circle()` and `ellipse()` take lengths
or `closest-side`/`farthest-side`, with an optional `at` position (one or two
lengths or position keywords). The default reference is the border box, or the
fill box on a web SVG element. Percentages follow its current size; a circle's
percentage radius uses its diagonal divided by √2. `polygon(evenodd, …)` uses
the even-odd fill rule. `path('…')` accepts SVG path data in fixed CSS pixels;
`url(#id)` references a `clipPath` on an SVG element. Other reference boxes,
calculations, relative length units and three/four-value positions are refused.
Basic shapes on SVG children (including groups, text and nested `svg`) are
web-only; a build targeting native hosts refuses a known basic-shape value.
Computed `url(#id)`, `path()` and `none` remain supported. A computed basic
shape on native SVG is ignored with a host note. Use a basic shape on a
surrounding box, or a `url(#id)` clip on the SVG element in `userSpaceOnUse`
coordinates without percentages instead.
`transition: clip-path` (and `all`) and `keyframes` move a box's clip on every host.
Two basic shapes of one kind move value by value, as CSS Shapes 1
([Interpolation of Basic Shapes](https://www.w3.org/TR/css-shapes-1/#basic-shape-interpolation))
says: an `inset()`'s edges and radii, a `circle()`'s or `ellipse()`'s centre and
radii when every radius is a length (not `closest-side` or `farthest-side`), and
a `polygon()`'s points when both have as many and the same fill rule. Two `path()`
clips with the same fill rule and the same commands move number by number. Any
other pair, `none` included, changes at once under a transition and half way
through a keyframe interval. Keyframes that leave out `from` or `to` take the
clip below them there: an earlier entry's in the `animation` list, or the box's own
`clip-path`. `keyframes reveal` with
`from clip-path="inset(0 100% 0 0)"` and `to clip-path="inset(0 0 0 0)"`, played by
`animation="reveal 600ms ease-out"`, uncovers a box from left to right. An SVG element
refuses `clip-path` in its `transition` and in the keyframes its `animation` names;
use a surrounding box. Keyframes that move `clip-path` cannot play on
`::view-transition-new` or `::view-transition-old`, or under `animation-timeline`.
An `animation` whose name is computed, on an SVG element or under
`animation-timeline`, is refused while any declared keyframes move `clip-path`;
name its keyframes with literals there (a choice of literals is checked). Its
other parts may be computed.
See [CSS Masking 1 §5](https://www.w3.org/TR/css-masking-1/#the-clip-path).

A task has one `every(ms, action)`, `after(ms, action)`,
`every(frame, action)`, or keyed `change(action)` entry, on the line under it:

```text
  task ticker mount
    every(1000, tick)
```
 The action is parameterless. `every` and `mount` millisecond intervals are
whole-number literals from 1 to 4,294,967,295; a gated or keyed `after` may take a
computed delay ("Retry backoff" below). The frame form has no delta-time argument and does not
catch up missed display frames. For deterministic tests, use the driver's clock.
The clock moves in advances, and one advance runs at most 4,096 timer actions
and `then`s (`TIMER_FIRE_LIMIT`), those that change nothing included; the rest is
refused, what committed is kept, and the clock stays at the last one's time. A
fast `every` under a long `clock +N` can reach it: tick slower or move the clock in steps.
A firing whose action changes nothing commits nothing: it wrote no state a new value, and
sent, refreshed and commanded nothing. Where a binding, derive, or a resource's argument,
`when` or `for … in` list reads `performanceNow()`, every firing commits and shows the time.

Use `change(action)` for work that must follow an input change, such as reading
layout or issuing a host command:

```text
  task reveal when visible key=selectedId
    change(reveal)
```

`key=` is required. The action runs once after the first committed state with an
open gate, then once after each changed key or reopened gate. It runs in a separate
commit after the host has applied the preceding commit, with no elapsed-time wait.
While it is due, a virtualized list's `visiblerangechange`, `reachstart` and
`reachend` wait, then come from where the action leaves the list, so a list it
moves (a keyed `scrollIntoView`) pages from there (LLP 1092 D14).
Pending key changes coalesce: the action reads the latest committed state. Closing
the gate cancels pending work. A refused action is spent until its key changes or
its gate reopens; a refused input commit queues nothing. On the agent's clock,
`clock settle` runs this work without advancing time. A reload starts fresh.
The compiler rejects an action that can write or refresh its own trigger's inputs,
including through derives, resource arguments, called actions, a mutation it sends
(its `refreshes` and its `then`) or other change tasks (`analyze-change-cycle`). Keep pure computed values in `derive`.
`change` takes no timer options; existing `after` and `every` schedules keep their
elapsed-time behavior.

On Android, these tasks can run while the activity is in the background and its
process can execute; they need no drawn frame. `every(frame, …)` pauses there.
Timers do not keep the process alive or bypass Android's
[Doze and App Standby](https://developer.android.com/training/monitoring-device-state/doze-standby)
restrictions. Use the background packages for work the system schedules;
an in-process poll cannot guarantee a timely alert while the app is suspended.

A task with `when` (a gated task), such as
`task hide when toast != "" key=toastUntil` with `after(5000, expire)`, has its
timer only while the gate holds, as an `if` arm has its nodes, and a new key
restarts it, as a new `for` key makes a new row
(LLP 1092). Nothing
runs when the gate changes: turning true arms the timer from that commit's time,
turning false drops it, and an idle task keeps no host awake and commits
nothing at rest. `key=expr` alone means `when true key=expr`. An `after` fires
at its deadline, its action seeing `performanceNow()` equal to it under a test's or the agent's
clock and no earlier on a device: clear without re-testing the time (a strict
`performanceNow() > until` can do nothing there). A repeat that missed ticks while the app was
suspended fires once on a device, so measure time with `performanceNow()`, never by ticks. The
gate is a bool, the key a string, number or bool, and a computed `after` delay a number; none
may read `performanceNow()` (`analyze-task-gate-clock`): gate on state and let the timer measure time. A
toast, a debounce (`when draft != saved key=draft` with `after(800, save)`), a
round's tick (`when screen == "play"`), a flight's frames
(`when flying` with `every(frame, step)`) and a sheet's opening
(`when top(nav).name == "icons" key=top(nav).id` with `change(reveal)`) are each
one gated task. A child at a bounded use may declare the same forms: each instance
starts its tasks when it mounts and their gates hold, and stops them when a gate
fails or the instance is destroyed. Actions run in that instance's frame. A
covered screen or hidden tab can stay alive, so pass its activity as a prop and
gate work on it; visibility alone grants no permission. Each instance of an
`every(frame, …)` task runs an action per frame while armed. Reload carries
compatible state and restarts timers, as it does for root tasks.
On the deterministic clock, equal-deadline tasks run in declaration order;
instances of one declaration run in creation order. A gate or key change keeps
that order; destroying and recreating an instance gives it a new place.

**Retry backoff.** On a task with `when` or `key=`, `after(expr, action)` takes a
computed delay in milliseconds (a whole number from 1 to 4,294,967,295; any other
value refuses the arming commit). The expression is evaluated only when the gate
turns true or `key=` changes, never while armed — `key=` is how the delay is read
again (LLP 1092 D8):

```text
  state waiting = false
  state attempt = 1
  state delayMs = 250
  task retry when waiting key=attempt
    after(delayMs, again)
```

Have `again` clear `waiting` and send the request. On failure, compute the next
`delayMs`, increment `attempt` and set `waiting` again; reset `attempt` to 1 on
success. The delay may not read `performanceNow()` (`analyze-task-gate-clock`).
`every`, `mount` tasks, and `wait=`/`max=`/`tolerance=` still take literal
intervals. A wait that must track a continuous value can use a gated
`every(frame, check)` and compare `performanceNow()` with its deadline; see
"Following the transport" for tempo.

**Repeating while a condition holds.** Use a task with `when` and `every`. The
timer runs only while the condition is true. Any action that makes it false
stops the timer.

```text
  state pulsing = false
  state dim = false
  task pulse when pulsing
    every(1200, step)
  action step
    if dim
      dim = false
    else
      if busy
        dim = true
      else
        pulsing = false
```

The first `step` runs one interval after the condition turns true. Do not build
a loop from mutations: a `then` cannot send its own mutation
(`analyze-then-self-send`). For a purely visual loop, use a CSS `animation`
instead.

`performanceNow()` is the runner's clock in milliseconds since this launch of the app (it
restarts at 0 on every launch, and a window opened later reads the same clock; the driver's clock under the agent, from 0), as the web's
`performance.now()`, not a date: a deadline of `performanceNow() + ms` sent to a server is
in 1970, and one stored is meaningless after a relaunch. Anything stored or sent takes
`time.epochAtZero + performanceNow()` ([timer recipe](recipes/timer-that-survives-relaunch.md)). For the date, read the reserved
`exactTime` source and add `time.epochAtZero + performanceNow()`. There is no
`now()`: it is refused (`type-now-renamed`) with those two repairs. Its fields, which a shape declares as it reads them:
`epochAtZero` (whole Unix milliseconds when `performanceNow()` read zero), `utcOffset` (minutes east
of UTC), `locale` (BCP 47, the first preferred language), `formatLocale` (BCP 47, the
regional format the platform's own formatters use: macOS and iOS's Region, so English
with a Korean region is `en-US` and `en-KR`, with the hour cycle the user forces as
`-u-hc-h23` or `-u-hc-h12`, so `Intl.DateTimeFormat(time.formatLocale)` writes the time in
the device's 12- or 24-hour cycle; Android's locale with that hour cycle; `locale` where a host keeps none apart),
`timeZone` (IANA), `resolvedLocale` (the language of the strings table the app shows,
`""` with no tables; for the page's own language with or without tables, read
`exactPage().lang`) and `seed` (a whole number
below 2^32, drawn once per launch, so `%` and `>>> 0` take all of it; mix a round
into it in 32-bit steps, as the [random recipe](recipes/random-and-shuffle.md) does). A read does not itself schedule a future render, and a
derive that reads `performanceNow()` is not read again as time passes, and when it is read
again differs by host. For a displayed value that must follow the clock, keep the
time in state that a timer's action (`task … every`) writes. Prefer `clock settle` to waiting for a transition in real time.
`time.utcOffset` is the zone's offset *now*: every host answers it again when the
offset at the clock's instant changes (a DST change, a new zone), checked before a
timer fires, so a midnight timer after the clocks change reads the new offset.
Under the agent it is the drive's zone at the virtual date, checked after each
`clock` (the JS target also before each timer inside one). It is not the offset
of an arbitrary timestamp: to show a past or future instant across a DST change
in the viewer's zone, format it in TypeScript with
`new Intl.DateTimeFormat(time.locale, { timeZone: time.timeZone })`.

Use admitted CSS transitions and keyframes. Check which properties animate and
which require optional capabilities. `-exact-spring(…)` (a `transition` timing
function), `-exact-exit-animation`, `-exact-layout-transition`, and presentation timelines have
specific documented behavior;
they do not admit arbitrary frame callbacks or a second app-state graph.

A window resize, including the commit that answers `exactViewport`, takes new boxes
without animating and ends the layout transitions under way.

A native list (`list appearance="auto"`) applies a change at once, as UIKit
does, unless a row carries a layout transition or an exit animation. Then a
change in which rows it holds, or in their order, animates on iOS: rows slide
to their new places and rows that come or go fade, with UIKit's own timing,
not the written duration. A list's first rows,
a restyle and a list out of a window still apply at once.

On iOS a `list` that is not a grouped native list moves the rows a commit or a row's exit
shifts from where they showed to their new places on one spring, as a collection view's
batch update does, once the list has settled. Reduce Motion, a frozen agent clock, a
scroll under way and an enclosing animation such as the keyboard's make the rows take
their places at once, and a resize moves none.

macOS and iOS play eligible box `translate`, `scale`, `rotate` and `opacity`
animations and transitions in Core Animation. A transform stays sampled when
the box takes input, contains an interactive view, uses a noncentral origin,
is sticky or has a layout transition. Filtered pictures also need sampling.
Mounting an interactive descendant returns a running transform to sampling.
On macOS, a box with `backdrop-filter` keeps its transform sampled so the
blur's sampling region follows it. Rounded background colours stay sampled
because AppKit can paint their fill on a separate layer or into an image.
The agent's clock still seeks these animations, and `layout` and `sample`
read them where they are shown; taking the clock returns transitions to the
engine.

As in CSS, a `transition` or `animation` value's units, keywords and function
names read in any ASCII case (`0.3S EASE` is `0.3s ease`), as do a `keyframes`
declaration's `from` and `to` selectors, units and keywords (`FROM opacity=0`);
the value's numbers are CSS's
(`1.s` and `infs` are no times), and a keyframes name keeps its case: in
`animation="Spin 1s EASE"` the name is `Spin` and `EASE` is the easing.

A `rotate` keyframe accepts the node's rotation syntax: an angle (degrees when
unitless), optionally with `x`, `y`, `z`, or a three-number axis. For example,
`to rotate="-90deg x"` folds a card edge-on. An angle-only keyframe uses the
node's declared axis, so `to rotate=-90` on `rotate="0deg x"` also folds about X.
An explicit keyframe axis overrides the node's; differing axes interpolate by
spherical interpolation, while a common axis preserves full turns. SVG elements
and route-transition pictures refuse spatial keyframes because their native
transforms are 2D; animate a surrounding box or a box inside the route instead.

In a virtualized list, `-exact-animation-trigger="view"` (the default) holds a
prefetched row's animations until the row first overlaps its list's port.
`"none"` starts them on insertion. Reveal preserves authored pauses; leaving
and returning to the port replays only if the row was retired and mounted again.

## Motion that follows a scroll

A value that follows a scroller is a scroll-driven animation, CSS's own, not a `scroll` action
that writes state (that runs a round trip behind the scroll):

```contract
keyframes follow
  to translate="-1000px 0px"
keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    column timeline-scope="--cols"
      row overflow="hidden" width="12rem"
        row flex-shrink=0 animation="follow 1s linear both" animation-timeline="--cols" animation-range="0px 1000px"
          text "Names"
      row overflow-x="auto" width="12rem" scroll-timeline="--cols x"
        text "Columns"
      column overflow-y="auto" height=300
        for i in range(20) key=i
          view height=60 flex-shrink=0 animation="fade 1s linear both" animation-timeline="view()" animation-range="entry"
```

- **Timelines:** `scroll-timeline` (or `-name` and `-axis`) on a scroller is its offset;
  `view-timeline` (`-name`, `-axis`, `-inset`) on any node is that node crossing its nearest
  scroller. `animation-timeline` names one, or is `scroll()`, `view()`, or `none` (detached,
  so the animation never advances on the clock); a sibling's name needs `timeline-scope` on a
  shared ancestor. One timeline per node and kind.
- **Ranges:** `animation-range` takes lengths and percentages of the timeline, and on a view
  timeline `cover`, `contain`, `entry`, `exit`, `entry-crossing` and `exit-crossing`, each
  with an optional length or percentage.
- **Paint rows only:** keyframes under a timeline animate opacity, transforms, colours,
  `visibility` and `box-shadow`. Every host moves them in the scroll's own frame; the web leaves them to the
  browser, and a browser without scroll-driven animations shows the nodes' own values.

Transform springs retain velocity when interrupted. An SVG path's `d` instead
plays the spring as an easing curve: retargeting starts from the displayed path
with no inherited velocity, including when toggling back (LLP 1055.000 D15,
LLP 1062 D3). This is the same on the web and native hosts. Use a transform for
a rigid path move that must keep its momentum.

To seed a translate spring from an authored pan, write
`-exact-translate-velocity=` followed by a string such as `"800 -600"`: finite x and y
velocities in logical CSS pixels per second. In `panrelease(vx, vy)`, clamp or adjust
each axis, then update this row and the translate target in the same action.
`"0 0"` starts from rest, including on cancellation; omission or Contract `none`
(without quotes) preserves an interrupted spring's velocity. For example, bind
``-exact-translate-velocity=(released ? `${vx} ${vy}` : none)``. Changing only velocity
never restarts motion. Enabling a translate spring after `transition="none"` can
start from nonzero velocity even when the endpoint equals the current position.
The row persists: clear it when a new drag begins or before an unrelated target
change that should inherit velocity. It has no effect on an easing transition or
with `transition="none"`.

Computed animation longhands cannot accompany a literal list in `animation` or
another longhand. For a list that changes with state, compute the complete `animation`
shorthand, including each animation's play state or duration.

On iOS and iPadOS, a touch pinch reports its scale and viewport midpoint
alongside a scroll. Use `pinchrelease` to [change a grid’s columns](#changing-a-grids-columns)
when either finger lifts; keep buttons (and `wheel` with `ctrlKey` on desktop)
for hosts where `pinchrelease` is silent. A test's `tap "grid" pinch 0.5`
pinches about the grid's middle, or with `at x y` about that point from the
grid's top-left: the binding hears `pinch` on the way to 0.5, then one
`pinchrelease` at it, each with that midpoint in the viewport.

For drawing and pointer-tracking, `pointerdown`, `pointermove` and `pointerup`
hand an action that takes it a `PointerEvent` (`offsetX`/`offsetY` from the
node's content box, `button` and `buttons`, `pressure`, `pointerType`,
`pointerId`, `isPrimary`, and `clientX`/`clientY` from the viewport, `frame()`'s space), on
any node, a canvas included; set `touch-action="none"` on a drawing surface.
To track one contact, use `isPrimary` to admit the first touch or pen of
its type in the window, then track its `pointerId` until it ends.
The web browser fixes `touch-action` when the touch starts. On iOS, the host
reads it when UIKit asks whether the pan may begin, so a write in that touch's
`pointerdown` applies there. For the same behavior on every host, set `none` before the
touch starts (LLP 1057.001). On Linux, Windows and Android a finger that moves past the slop
along a direction (`pan-left`, `pan-right`, `pan-up`, `pan-down`) that `touch-action` keeps
from panning, on its node or on an ancestor up to and including the nearest box with `auto`
or `scroll` overflow on that direction's axis, stays the page's: its `pointermove` and
`pointerup` are delivered. The host reads those directions when the finger goes down.
On Android a permitted direction with no scroller on its axis leaves the page hearing moves
and the perpendicular axis open. That crossing can begin an authored `pan` and disarms a
plain `press`. The lift sample can also cross slop and disarm the press.
Any button goes down, numbered as the DOM's: `button` 0 primary, 1 middle, 2
secondary, 3 back, 4 forward (-1 on a move), `buttons` bits 1, 4, 2, 8, 16. A
`contextmenu` action may take the same record, where the click was. On the web,
on macOS for a right-click or Control-click (except over a canvas that takes
the pointer), and on Windows over a text field, the host still shows its own
menu unless the action calls `preventDefault()`, as one that draws its own menu
must; a `contextPopover` hides that menu without it. On the wasm web target, if
the event cannot answer before its DOM listener returns because it is queued
behind a held batch, a due `change()` task or a loading module, the listener
prevents the browser's menu. The back
and forward buttons go Back and Forward at their release, as a browser's do,
unless a `pointerup` handler calls `preventDefault()`. `wheel` hands a `WheelEvent` (deltas,
modifiers; a trackpad pinch is a Control-held wheel) and `preventDefault()` keeps
the scroll from happening; `drop` hands a `DragEvent` whose `files` is `Picked[]`
(each `path` a `doc:` handle of any type, a folder's included, with `name`, `type`,
`size` and `width`/`height`/`duration` as `none`), with the drag's `text` and `url`,
and takes a file drag over a field inside its node (a dropped file is lent:
copy an attachment the app keeps, [taking a drop](recipes/drag-in.md)), and says with `dropAccept`
which drags it takes, the platform showing copy or forbidden as a drag moves
([dragging between parts of the app](recipes/drag-between.md)); an app can show a drop
overlay at `dragenter`, which the `drop` action clears when the drop lands
and `dragleave` clears otherwise, and `dragover` tells a node where the drag is, at most once a frame, to draw where a
drop would land (it decides nothing); a `paste`'s `ClipboardEvent` carries `files` too. See
[Pointer](contract-grammar.md#pointer) and [Clipboard](contract-grammar.md#clipboard).
A Paste button can send a mutation that calls `@exact/clipboard`'s `readText()` with the
`clipboard.read` grant. To insert the result at the caret, call `setRangeText(id, text)`
when the mutation answers. On Android the window needs input focus. A Paste image action uses `read()`
and `await item.getType("image/png")` to get a sanitized PNG under `app:/tmp/`.

Use `keycapture=shortcut` on a container when its shortcut must run before
the focused field's `key=` handler. Capture runs outermost first, then the
target's capture and `key` handlers, then `key` bubbles outward. A capture
handler can call `stopPropagation()` to end Exact's dispatch to the remaining
handlers of that key, including the target's `key` handler when called there;
on the web, the browser goes on delivering the DOM event. `preventDefault()`
keeps the field from editing. The container gains no Tab stop from `keycapture`
alone.

`key` is the DOM's keydown and `keyup` its keyup; an action that takes it hears
a `KeyboardEvent` (`metaKey`, `code`, `repeat`, `isComposing`, …). An Enter or
Escape handler at a field skips `e.isComposing`, as web code does: on the web
the Enter that picks an input method's candidate arrives composing. On the web an Escape
that an input method sends while it composes text in a sheet's field cancels the
composition and leaves the sheet open. On the web, macOS, iOS, tvOS, Linux,
Windows and Android targets,
`compositionstart=` and `compositionend=` on a plain text `input` or plain
`textarea` each pass the field's full value; the end follows any `input` from
the same commit and precedes `change`, except on the web JS target when
reconciliation takes focus from a composing field (for example by disabling
it), where `change` runs first, as before `blur` (the terminal and watchOS
refuse both attributes by name). Track a held modifier as a
page does: set it from the event on every keydown and keyup, and forget it when
the window loses the focus, since a key let go in another app sends no keyup
(the page's `window` `blur`). `exactPage().hasFocus` turning false gates the task
that forgets it, and the hint shows only while the window has the focus:

```contract
shape Page
  hasFocus: bool

component Hints
  resource page = exactPage() as shape Page
  state meta = false
  action held(k: string, e: KeyboardEvent)
    meta = e.metaKey
  action forget()
    meta = false
  task release when meta and not page.hasFocus
    after(1, forget)
  view
    column key=held keyup=held testId="list"
      if meta and page.hasFocus
        text "⌘ held"
```

Drive it with `type "list" key "Meta" down`, `prefer has-focus false` and
`clock +1`. While an input method composes text in a field on macOS or iOS, a
modifier's own keys still reach these handlers, and a ⌘ chord commits the
composed text first (its `input`, then the chord's `key`), so a composer's
⌘Enter `key` action sends what was typed; a button that declares ⌘Enter is not
pressed then. See [Keys](contract-grammar.md#keys).

A long-press or right-click menu is a `popover` the node names with
`contextPopover="<id>"`: its `button` rows (with `popovertarget="<id>"
popovertargetaction="hide"`), `link` rows, which follow their link (Call as
`link href="tel:…"`), `hr` separators and `role="group"` sections of rows
(`contract vocab menu`) are the menu, and one row with
`contextPreview=true` is the preview, whose `press` is what tapping the preview
does (open the conversation). iOS presents UIKit's context menu, with the row
lifting and the preview popping into the screen its press pushes; macOS an
`NSMenu` without the preview; the web and the default agent open the popover anchored to
the node. On iOS a header's pressable title (a group with a `press` around the
heading, a `button` or a `row`) with a `contextPopover` opens its menu from the navigation bar's title; the
title's avatar, if it has one, lifts alone when the popover is written with no preview
row, which is read as the press begins, before the group's `contextmenu` runs. The menu needs the popover menu-shaped (LLP 1021
D3): each row its text and at most one `image`, with `aria-checked` for a checkmark (on the web a menu with a row
that carries `aria-checked` gives each of its own rows a leading column, and a checked row draws a checkmark there);
a row with anything else beside its label (an icon box) makes macOS open the
painted popover anchored to the node instead. On iOS, tvOS and macOS a row's
raster image that sets `-exact-tint-color` is a template: the menu draws it in
the row's ink, as it draws a symbol (dimmed when the row is disabled, and red
when it is destructive on iOS and tvOS). A raster image with no tint keeps its
own colours. The node's own `contextmenu` action runs first, so one popover can
serve every row of a list. A node inside an open popover opens its menu over
that popover, which stays open, as HTML nests them. The default agent opens it with
`tap <node> contextmenu` (LLP 1021 §5.1). On an iOS simulator under `--touch platform`,
use a [real long press](recipes/ios-driving.md).

The order of a menu's rows is the platform's unless the menu's trigger says otherwise.
UIKit's own order puts the first row nearest the finger, so a menu that opens upward
from a button near the bottom of the screen shows its rows last first. `menuOrder` on
the trigger (the `popovertarget` button, a `header` button that opens a menu, or the
node with `contextPopover`) says it: `"fixed"` keeps the rows as written wherever the
menu opens (a list of presets), `"priority"` always puts the first row nearest the
finger, and `"automatic"`, the default, is the platform's. iOS and tvOS set it as
`preferredMenuElementOrder`; the web, the Mac and the other hosts always show the rows
as written, so they have nothing to apply.

A pick closes a native menu unless the author keeps it open, for a menu that takes several
picks in a row, such as a filter's tags. `keepsMenuPresented=true` on a menu's or a
submenu's popover column keeps it open for that column's own rows, not for the rows of
the submenus they open; on a row it says it for that row, and `false` there closes the
menu again. Those rows leave out `popovertargetaction="hide"`, which still closes the
menu, as it does on the web; so does a row that follows a link or opens a dialog or
another popover. iOS sets UIKit's `keepsMenuPresented` on the row and, after each pick,
updates the open menu in place: its checks, titles and subtitles, rows that come or go,
and an open submenu's header. Two UIKit limits apply on iOS: a row that hides only its
submenu closes the whole menu, and a bar button's menu closes when the button's image
changes. A long-press menu that a hardware keyboard's menu key opens is an edit menu,
which UIKit cannot update, so it closes at every pick. Android and Linux also keep the
menu open and redraw it after each pick. There a row whose `commandfor` or `popovertarget`
invokes a popover or dialog closes the menu, also when its `press` has just set it. A Linux status
item's menu is drawn by the desktop and closes at every pick.
The web already keeps a menu open until a row hides it. macOS, tvOS and Windows close the
menu at every pick, and it shows the new checks when it opens again.

### Ask Siri

On iOS 27, where the new Siri is available, UIKit adds its Ask Siri item to a
context menu that a draggable node's own view opens, and Siri takes what the drag
carries ([dragging out](recipes/drag-out.md)). So `draggable` on the node that names
`contextPopover` brings it; `draggable` on an image inside that node does not. UIKit
also adds it to a menu with a row titled as the system's Copy, in the device's
language; what Siri takes from such a menu is not known. No attribute adds the item or
removes it (LLP 1094.000 D4). The simulator never offers it: a drive shows it there
with `prefer ask-siri available` under `--touch platform`, which presents UIKit's own
menus.

### A lift's outline and ground

On iOS and iPadOS, UIKit lifts a node in its own outline for a drag and for its context menu:
its `border-radius`, else its `clip-path` cut to the node's box (on the node's own fill, or
clear where it has none, so what the path leaves unpainted shows the screen), else its
rectangle. A node with a `border-radius`, a filter, or content a canvas places lifts as it
would with no `clip-path`. `-exact-lift-shape` gives that
outline instead, as one of `clip-path`'s shapes on the border box, and it may reach past the
box, so a tile with no background lifts on a padded platter without moving its layout:

```
link href="/peaks" draggable=true dataTransfer=DataTransfer(text="Peaks")
  -exact-lift-shape="inset(-12px round 20px)"
```

Make the platter's corners concentric with the content's: a grid rounded at 8 points, padded
by 12, takes a radius of 20. A corner written `round` is drawn as Apple's curve, as UIKit draws
its own platters. UIKit grows an `inset()` with one radius well under half its shorter side
smoothly from the lift's first frame; a circle or any other shape shows the node's rectangle for
a few frames first. The platter's ground is the node's own fill, or UIKit's white (black in dark
mode) where it has none; `-exact-lift-background` sets it, `transparent` for none. Layout, hit
testing and accessibility don't change, and other hosts draw no platter. The compiler refuses
both inside a grouped list's section and on an inline run (LLP 1094.000 D4, LLP 1077 D20).

A drag's `url` (`DataTransfer(url=…)`) must be a web link: it starts with `http://` or
`https://` (in any letter case), has a host, and holds no space or control character
(write a space as `%20`). The runner refuses and journals (`drag: refused: …`) a `url`
that is not one; the journal line gives the reason and not the URL.

### Tips

`tip="<title>"` on an element is a tip that teaches it (LLP 1035.006.000), with
`tipMessage` under the title and `tipImage` a symbol beside it (`symbol:<role>` or
`symbol:sf/<name>`). The element's `id` names the tip, which the platform remembers across
launches, so the build refuses a `tip` without an `id` (`lower-tip-id`), and a `tipMessage`,
`tipImage` or `tipDone` without a `tip` (`lower-tip-parts`). `tipDone=<bool>` says the person
has done what it teaches; once true the tip is retired for good. iOS, iPadOS and macOS show
it as TipKit's popover over the element, or over the navigation bar or toolbar item drawn
for a header's button, when TipKit says it may: one at a time in document order, while the
element is on screen and uncovered, never again after the person closes it. An empty title
is no tip, so a computed one offers it only when it applies. The web, Android, Linux,
Windows and the terminal have no tip system and show none: put nothing essential in a tip.
A plan that binds `tip` links the `tips` capability (TipKit and SwiftUI on Apple). The
driver's `state.tips` lists each tip's TipKit status, whether it shows and what it points
at. Recipe: `tips`.

### Changing a grid's columns

Pocket Lab groups frames into fixed-height rows keyed by row number. Give
each cell its frame's stable id (`frame-0`, `frame-1`, …). Before changing
columns, read the hit cell and its vertical position inside the grid. The
keyed scroll restores that position for the frame's new row. Its column
follows its index in the new layout. This example uses an untransformed
list with zero border and padding. The wheel's offsets are from its content box.

```contract
component Grid
  state columns = 4
  state wheelColumns = 4
  action reflow(next: number, x: number, y: number)
    let cell = match elementsFromPoint(x, y).filter(id => id.startsWith("frame-")).at(0) { case some(id) => id, case none => "" }
    let index = match parseNumber(cell.slice(6)) { case some(n) => n, case none => -1 }
    if index >= 0 and next != columns
      let top = frame(cell).y - frame("grid").y
      columns = next
      scrollIntoView("grid", floor(index / next), offset=-top)
  action pinched(scale: number, x: number, y: number)
    let next = min(7, max(2, round(columns / scale)))
    reflow(next, x, y)
    wheelColumns = next
  action wheelZoom(e: WheelEvent)
    if e.ctrlKey and e.deltaY != 0
      preventDefault()
      let next = min(7, max(2, wheelColumns + e.deltaY / 100))
      wheelColumns = next
      reflow(round(next), frame("grid").x + e.offsetX, frame("grid").y + e.offsetY)
  view
    list id="grid" appearance="none" virtualized=true height="100%" pinchrelease=pinched wheel=wheelZoom
      for r in range(ceil(10000 / columns)) key=r
        row
          for c in range(min(columns, 10000 - r * columns)) key=c
            box id=`frame-${r * columns + c}` width=`${100 / columns}%` height=80
```

### A list inside a draggable sheet on iOS

Put `heightDragFor` on the list and give its ancestor the named `id`. One
contact expands the sheet, then scrolls the list. On the way down it takes
the list back to its start, then lowers the sheet. A contact that moved the
sheet sends its displayed height and its velocity in points per second to
`heightrelease`. A contact that only scrolled can coast on its own.

This sheet has stops at 160, 320 and 480. A slow release chooses the nearest
stop (the higher one at a tie). A flick takes the next stop in its direction.

```contract
component ReadingSheet
  state px = 320
  action snap(height: number, velocity: number)
    if velocity >= 250
      px = height < 320 ? 320 : 480
    else if velocity <= -250
      px = height > 320 ? 320 : 160
    else
      px = height < 240 ? 160 : height < 400 ? 320 : 480
  view
    column id="sheet" height=px min-height=160 max-height=480 box-sizing="border-box" transition="height -exact-spring(300,30,1)"
      list heightDragFor="sheet" heightrelease=snap flex=1 min-height=0
        for n in range(24) key=n
          text `Row ${n}` height=50
```

On iOS 26.5, UIKit settled to 320 from a held height of 399.00 and to 480
from 400.33. At a release height of 376.33, +241.62 points/s stayed at 320
and +266.77 advanced to 480. The example chooses 250 within that bracket.
UIKit also stayed at 320 from 338.33 with a speed of +379.09, so a single
cutoff only approximates its flick decisions across release heights.
UIKit's inset sheet and an unscaled in-page box can reach different heights
on the same finger stroke.

### Swipe to reply

An element takes one `swipe=action` and, beside it, exactly one of `swipe-follow`, a swipe
the node follows, or `swipe-flick`, the platform's flick (below). `swipe-follow="right"`
moves its node with the finger: it follows up to 64 points, then a fifth of the finger's
travel, and the action runs if the node is at or past 64 points when the finger lifts.
`swipe-follow` is the quoted `"right"` or `"left"` written on the element; for a direction
that depends on data, write two `if` branches. A finger reaches it only with a
`touch-action` that leaves it the sideways drag: write `touch-action="pan-y"`, which leaves
vertical drags to the list (`none` keeps both from the page). A `transition` on
`translate` springs the node back after the lift; without one it jumps back. The node's
first child with `swipeIndicator=true` goes from its own `opacity` and `scale` to 1 as the
swipe reaches 64 points, and back by its own `transition` after the lift (not in a painted
content region's picture, which follows a row with no indicator); both are optional. Give the node `position="relative"`, so an absolute indicator
is placed against the node and not against the row around it. `symbol:reply` is a speech
bubble (SF Symbols' `bubble.left`); Messages' left-turning arrow, `arrowshape.turn.up.left`,
has no named symbol, so an app declares it as an icon token. The iOS host plays a selection
haptic as the swipe crosses 64 points, so the action plays none. `apps/messages`' bubble
is a whole example.

`swipe-follow="left"` is the mirror, for Discord's reply or a bubble of your own on the
right: the node follows a leftward drag and the action runs at or past 64 points to the
left. A node follows one direction. The directions are the screen's, in a right-to-left
layout too. Neither reveals buttons: a row's Delete is `delete=` (`contract vocab swipe`).
On a paragraph's run, put it on the paragraph or a box instead: only the web gives a run a
view of its own. `tree` names the event `swiperight` or `swipeleft`.

```contract
component Thread
  state replyTo = ""
  action reply(id: string)
    replyTo = id
  view
    column align-items="flex-start" padding=12 gap=8
      box position="relative" swipe=reply("1") swipe-follow="right" touch-action="pan-y"
        transition="translate -exact-spring(300, 30, 1)" testId="bubble-1"
        image "symbol:reply" swipeIndicator=true position="absolute" left=-32 top=8 opacity=0 scale=0.5
          transition="opacity -exact-spring(300, 30, 1), scale -exact-spring(300, 30, 1)" aria-hidden=true
        text "Lunch tomorrow?" padding="8px 12px" border-radius=18 background-color="-exact-fill"
      if replyTo != ""
        text "Replying to “Lunch tomorrow?”" testId="reply-bar"
```

```contract-test
test "a swipe right answers the message"
  tap "bubble-1" drag 100 0 from 40 10
  clock settle
  expect tree has "reply-bar"
```

A test's drag is a real touch on an iOS simulator: start it where 100 points stay on the
screen and at least 20 points from the window's left edge, which iOS keeps for its back
gesture, and `clock settle` after it, so the spring back has ended when the screen is read.
Drive a node that follows with `drag`, not `swipe`, whose flick also carries it past 64
points on iOS.

### A flick that puts the keys away

`swipe=action` with `swipe-flick="down"` is the platform's discrete swipe: nothing
follows the finger, and the action runs once when iOS recognizes a quick flick down on the
node or anything inside it, its field included. UIKit arbitrates it with the other gestures
under the finger, as it does any swipe: a field whose text overflows scrolls instead. Only
iOS has it, so give the effect a control as well (the keyboard recipe's Done). A swipe fires
nothing where UIKit draws its own control in a node's place (tabs it draws as a segmented
control, a bar's item, a native menu's item, a grouped list's cells): put it on what the
page draws. `lower-swipe-unseen` names one inside a grouped list.

```contract
component Composer
  state draft = ""
  action edit(text: string)
    draft = text
  action hideKeys
    blur("composer")
  view
    column swipe=hideKeys swipe-flick="down" testId="composer-bar"
      textarea id="composer" testId="composer" value=draft input=edit field-sizing="content" max-height=120
```

`tap "composer-bar" swipe down` drives it on iOS under `--touch platform`, and in a test
file, which takes real touches for it: a real flick, a fast drag of 120 points from inside
the target and the viewport, which UIKit's recognizer reads. Without real touches it is
refused, since nothing else reaches the recognizer. The reply says the touch was
delivered, not that UIKit recognized it, so read the action's effect (the keyboard here).

### A confirmation

"Remove book?" with a message, Cancel and a destructive Remove uses
a `dialog role="alertdialog"`. Its `aria-label` is the
title, a `text` the message, each action a `button` with `press` that closes
it, and one Cancel, a closing `button` without `press`. Open it from a button
(`commandfor="<id>" command="show-modal"`) or from any action with
`showModal("<id>")` — a context-menu row's `press` asks before it deletes:

```
action askRemove(id: string)
  pending = id
  showModal("remove")
…
dialog id="remove" role="alertdialog" aria-label="Remove book?"
  text (title + " will be removed from your library.")
  button press=remove(pending) destructive=true commandfor="remove" command="close"
    text "Remove"
  button commandfor="remove" command="close"
    text "Cancel"
```

iOS shows the centred alert, its Cancel kept; the web its modal `dialog`;
macOS `NSAlert`, a sheet on the window, its Cancel on Escape and Return on the
one `buttonStyle="filled"` button that is not destructive, when there is exactly
one (LLP 1115.000 D7.6). Text, a cancel and at most three buttons make an
alert; several actions with no text (an "Open in…" chooser) make an action
sheet, unanchored on an iPhone (its Cancel drawn) when it has a Cancel and a popover
at its invoker when it has none, so a tap outside can dismiss it (LLP 1115 D6).
An alert has no outside, on every host (LLP 1115.000 D13.4): Escape and Back
cancel it (the Mac's one-button alert excepted, below) and a tap or click beside it does nothing, which is `closedby="closerequest"`,
implied for the alert's shape, so leave `closedby` unwritten. Write
`closedby="any"` only to ask for the platform's dismissible form in its place:
an action sheet on an iPhone (a popover on an iPad), a dialog a click outside
closes on the web, a sheet a click on the window behind it closes on the Mac, a
Material dialog a tap outside cancels on Android.
`close("<id>")` from an action closes it as its Cancel does.
Escape (and Command-period on the Mac), Back and a dismissal outside it are
HTML's close request: the `dialog` hears `cancel`, then `close`. Its Cancel, an action
and `close("<id>")` fire `close` alone, as a `command="close"` button does in a
browser. iOS reports a hardware Escape at its alert as the Cancel's tap, so
there it fires `close` alone.

On the web, Linux, Windows and Android, `cancel` runs before dismissal and a
`cancel` action (or an action it calls) can call `preventDefault()` synchronously
to keep the dialog open (on the web, by cancelling the browser's `cancel` event) —
for instance, to ask before discarding unsaved edits, then call `close("<id>")` on
confirmation. HTML's
[close-watcher rules](https://html.spec.whatwg.org/multipage/interaction.html#close-watcher-infrastructure)
make Escape cancelable only while the window has history-action activation: a
refusal consumes it and Escape grants none, so a second Escape with no click or
key between still closes the dialog, whereas a backdrop click under `closedby="any"`
is always cancelable. `close("<id>")` and `command="close"` fire no `cancel`.
Whenever the browser closes the dialog all the same, `close` still fires, so reset
in `close` any confirmation state that `cancel` set. A close request made while
another commit is evaluating and settling its writes (for instance, a script
reached during settlement calling `requestClose()`) cannot be refused: the `cancel`
action joins that commit and the dialog closes. Host commands such as
`focus("<id>")` run after that phase, so a close request from a DOM `focus`
listener runs in its own commit and can still be refused. On macOS, iOS and
tvOS, Escape, Command-period, tvOS Menu, a backdrop press under
`closedby="any"` and an iOS sheet swipe ask `cancel` synchronously before
dismissal and keep the dialog open when `cancel` calls `preventDefault()`
(including `NSAlert` on macOS; on iOS and tvOS an alert-shaped `dialog` whose
`cancel` calls `preventDefault()` presents as a sheet or top-layer dialog
rather than `UIAlertController`, while a passive `cancel` keeps
`UIAlertController`). Linux, Windows, Android and the web (JS and wasm) also
keep the dialog open; Terminal does not yet.

An alert that only tells ("Couldn't save the note." and OK) is a `text` and its
one closing button, with no action: iOS's alert with that one button, macOS's
`NSAlert` with it as the default (Return presses it and Escape does nothing, as
on AppKit's own one-button alert), the web's modal `dialog`, Material's dialog
on Android. Under `closedby="any"` it is the dialog's own sheet on the Mac, which a
click outside dismisses; iOS keeps the alert, since an action sheet drops a
lone Cancel in an iPad's popover. The action that learns of the failure sets the state its `text`
reads and calls `showModal("<id>")` ([tell the person something failed](recipes/error-alert.md)).

An alert's own `font-family`, written on the `dialog` or its class, applies to
its title, message and button labels on web, Linux, Android and Windows.
Android and Windows keep the platform face when the family is only inherited.
iOS and macOS keep the system face: `UIAlertController` and `NSAlert` have no
public font API, so the compiler warns when an alert requests a family there.

A prompt (a rename's, `Alert.prompt`) is the alert with a text field: an
`input` among its rows, which counts as its message when it has no `text`:

```
dialog id="rename" role="alertdialog" aria-label="Rename Pattern"
  input value=draft input=editDraft placeholder="Name"
  button commandfor="rename" command="close"
    text "Cancel"
  button press=rename disabled=(draft == "") commandfor="rename" command="close"
    text "Save"
```

iOS shows `UIAlertController` with the field (`addTextField`), macOS `NSAlert`
with it as the accessory view, the web the `dialog` with the field on a line of
its own. The field is the authored `input`'s, going through its machinery: the
input's value writes reach it (what is typed stands until the page writes the
value), its `placeholder`, keyboard, `disabled`, `readonly`, `maxlength` and
`beforeinput` are its, each keystroke is its `input` and the end of editing
its `change`, so the action's `press` reads what was typed. Return is one
rule on every host: the input's `key` handlers hear it first (and may prevent
it); a field with a `submit` handler then commits and runs it, and that is
all, as a hand-built field whose delegate handles Return; any other commits
its edit and presses the first action that is not destructive,
whatever `buttonStyle` says; while that action is disabled Return does nothing, so a Save with `disabled=(draft == "")`
opens dimmed and enables as a name is typed. iOS draws no action bold, as a
hand-built alert does not, unless the action Return presses says
`buttonStyle="filled"`: then it is the alert's preferred action, bold. (An alert
with no field prefers its one filled action that is not destructive, as the Mac
makes it the default button.) Only the alert's shape takes
one field at a time: with it, a cancel and at most three buttons, no `for`
(`lower-alertdialog` says which row breaks it).

On iOS and Android, a native menu button's second `text` is its subtitle.
A menu item leaves out a child of its `button` that is `display="none"`: a
text, an image, or a box, which then does not keep the menu from being the
platform's.
A menu item also leaves out a text or an image in a custom `button` that
`visibility` hides (`hidden` or `collapse`).
In a custom `button`, two block texts in a block button or two texts in a flex
column supply the title and subtitle. The second may sit inside an `if`.
Side-by-side texts or an absolutely positioned count form one title.
In a custom `button` on iOS and macOS, a text that is `display="none"`,
`aria-hidden` or hidden by `visibility` is in neither.
There a menu button left with no words, custom or native, is titled by the
text its `aria-labelledby` names, else by its `aria-label`.
On Android a checked item keeps its symbol leading and shows the check trailing.
Without a symbol, the check is leading. A menu button’s `aria-label` names its
item for accessibility on iOS and Android, except an iOS row that opens a
submenu, which UIKit reads from the title and subtitle it shows. Without an
`aria-label`, Android’s reader uses the exposed text, falling
back to the painted title and subtitle when all the text is decorative.
Windows window and status menu flyouts draw only the title line. When a checked
item has a symbol, the flyout shows the symbol alone.

A submenu is a row whose `popovertarget` names another menu popover (`Copy ▸
path / link`): a submenu `NSMenuItem` on macOS, a nested `UIMenu` on iOS, and
on the web and under the agent the nested popover, opened by `tap <row>`. Place
it beside its row with `position-area="right span-bottom"`; give its items
`popovertarget="<outer menu id>" popovertargetaction="hide"` so a choice closes
the whole menu; write no `press` on the row that opens it (a native menu never
runs it); and draw the web's `›` as an `aria-hidden` text, since the native
menus draw their own arrow (LLP 1021 §5.2). A Windows flyout row that opens a
submenu draws WinUI's chevron at its right edge, under `direction: rtl` too; a row that
opens a dialog draws none. In a menu on the painted hosts, Up and Down move the
focus, and Right opens the focused row's submenu with its first enabled row
focused. Right does nothing on a row that opens none, and Left does nothing,
because a submenu replaces its parent. An alert keeps Left and Right for its
buttons.

Use `aria-keyshortcuts="Mod+Shift+O"` for the primary shortcut on every
host. On Apple platforms it takes Command and files in the Mac menu bar
as a `Meta` chord. Elsewhere it takes Control. The web writes the
resolved chord to the DOM once the browser supplies its platform.
Draw the cap with `text formatShortcut("Mod+Shift+O")`. The server leaves it
empty. The client shows ⇧⌘O on Apple platforms and Ctrl+Shift+O elsewhere.
See [Apple’s modifier order](https://developer.apple.com/design/human-interface-guidelines/keyboards/)
and [Microsoft’s key names](https://learn.microsoft.com/en-us/style-guide/a-z-word-list-term-collections/term-collections/keys-keyboard-shortcuts).

For the Mac menu bar, put `-exact-menu="app"` on an ordinary button to add
an item without a shortcut. Literal destinations are `about` (directly under
About, where Check for Updates… goes), `app`, `file`, `edit`, `view`, `go`,
`window`, `help`, and `none` (no item: the chord stays a shortcut);
explicit placement overrides the usual `aria-keyshortcuts` chord filing. A
placed item shows and takes the button's chord holding ⌘, or else one holding ⌃
(`aria-keyshortcuts="Control+Space"`); a chord of ⌥ or ⇧ alone stays out of
the menu, since those type. ⌃Space is macOS's default shortcut for Select the
Previous Input Source, and where it is on the system takes it first. Its
accessible label or text titles it, and `disabled` disables it. An item in the
app menu or Help is the app's, so it stays enabled while no window is key and
under a sheet or a Contract modal dialog. Keep the button reachable: the agent taps it,
and other hosts show that ordinary button, with no application menu.
On the root, `-exact-menu-remove="show-tab-bar close-all"` removes
selected standard items. Its whitespace-separated list must be literal; unknown
ids and non-root use are refused. The fixed ids are `close-all`, `show-tab-bar`, `show-all-tabs`, `enter-full-screen`,
`minimize`, `zoom`, `bring-all-to-front`, `show-previous-tab`, `show-next-tab`,
`move-tab-to-new-window`, `merge-all-windows`, `back` (Go ▸ Back), `forward` (Go ▸ Forward), `develop` (the
Develop menu; its chords, ⌘R, ⌘O or ⇧⌘O, ⌘D and ⌥⌘T, stay. `EXACT_DEV_MENU=0` at launch, or at build
when the launch sets none, removes the menu and its chords), `paste-and-match-style`, `find`,
`spelling-and-grammar`, `substitutions`, `transformations`, `app-help` (Help ▸
*App* Help), `actual-size`, `zoom-in`, `zoom-out`.
Other standard items remain; other hosts ignore removal.
`-exact-menu-keys="close-window=none"` on the root keeps File ▸ Close Window
with no chord, so ⌘W reaches the page; declare `-exact-menu-remove="close-all"`
with it, or AppKit's Close All ⌥⌘W shows as a row of its own.
`close-window=Meta+Shift+W` gives it ⇧⌘W instead: one `aria-keyshortcuts`
chord with `Meta` or `Mod` that is not the host's or the system's own. View has Actual Size
⌘0, Zoom In ⌘+ and Zoom Out ⌘-, a page zoom as a browser's: the viewport,
`px` and `rem` all follow it; an app's own zoom commands set it with
`setPageZoom(factor)`. See the grammar’s “The Mac’s menu bar”.

Two more presentations of a button reach past the window
(LLP 1133.025 D4, D5). `dock` beside a menu
id, or alone, also files the button in the app's Dock menu:
`-exact-menu="file dock"` is New Conversation in File and in the Dock menu.
`-exact-menu="status"`, alone, places the button in the macOS menu bar, the
Windows notification area, or the Linux desktop tray (StatusNotifierItem over
the session bus on Wayland and X11 where a watcher runs; X11 refuses the XEmbed
tray by name). Its text or
`aria-label` is the item's title and tooltip, one `img` or `svg` child its
image, and its `popovertarget` menu the item's menu. On macOS the image is
a template. On Windows a `symbol:` uses the taskbar's text colour, an `svg`
is drawn as authored, and a file-backed `img` is contained at the current
display's small-icon size and reloaded when its DPI changes. The app's icon
is the fallback when the image is absent, still loading or fails to load.
On macOS a click opens the menu or runs `press` when there is no menu. On
Windows a left click runs `press` or opens the menu when there is no `press`
handler, and a right click opens the menu. Windows anchors the menu to the
icon's rectangle and keeps it clear of the taskbar, including one that hides
automatically. In a Linux desktop window (Wayland, or X11 checked under Xvfb)
the panel draws the menu and item activation runs `press` when the button
declares it. On these hosts the button takes no room in the page. Other hosts
(including DRM/KMS and headless Linux) keep it as an ordinary button. The menu
ends with Quit in a Linux desktop window and in a macOS accessory app, or with
Exit on Windows. `-exact-menu-remove="status-quit"` removes that item. On
Windows a placed status item leaves the close button closing the app, as
Windows' guidelines advise; only `keepRunning` makes it hide the window. Bare
`focus()` shows a hidden window on macOS, Windows, and Linux desktop windows
(X11 refuses `xdg_activation_v1` tokens and keeps winit's own focus and
attention requests). On those hosts, `hideWindow()` puts it away again with the
app still running under `keepRunning`. A one-window macOS app with a placed status item can also
hide its window. The host logs a refusal where the app cannot hide its
window. The agent lists the items as `state.statusItems` and `state.dockMenu`.

With `host.macos.activationPolicy` set to `"accessory"`, the first window
starts hidden. Selecting a route or sizing the window leaves it hidden.
In a Mac test, tap the status item that shows the window before tapping
a page control. For example, give the status button a test ID and call
bare `focus()` from its action.

```contract
component App
  state checked = false
  action check
    checked = true
  action showWindow
    focus()
  view
    main
      button "Show" -exact-menu="status" press=showWindow testId="show"
      button "Check" press=check testId="check"
```

```contract-test
test "show the accessory window"
  tap "show"
  tap "check"
  expect state checked == true
```

On the default test clock the window stays behind other apps and the
Mac host does not activate the app. Omit the first tap when testing
hidden launch.


## Geometry reads and native extensions

`frame(id)` and `measure("literal-id")` are action-only geometry reads returning
`Geometry` (`x`, `y`, `width`, `height`, `provisional`, `unavailable`). Handle `unavailable` and `provisional`.
Native answers are provisional while text in the subtree has estimated geometry,
or an image or video awaits its natural size. Accepted text measurements clear
the estimate at the next layout; unrelated subtrees keep their settled answers.
The id is an element's `id`, not its `testId`: a literal id no element in the view
has answers `unavailable` on every host, and the build warns (`lower-geometry-id`).
`frame` reads the last layout's border box
where the viewer sees it, as `getBoundingClientRect` does: in the viewport, through
every `translate`, `rotate`, `scale` and `transform` on it and above it (the bounding box of a
turned or sheared box), with every scroll offset above it (the page's too) applied, so a drop
target needs no scroll bookkeeping and a dragged card is where it shows. Natively a
transform in flight counts at its end value; the web reads it mid-flight. `measure`
reads the border box as if its `height` were `auto`, at the same origin, with every
other style kept: its in-flow content, plus its padding and border, within its
`min-height` and `max-height`, and the height opposing `top` and `bottom` insets
give an absolutely positioned box. So a navigation root whose children are all
absolutely positioned, with no padding, border or `min-height` of its own,
measures 0 however tall it is laid out. Motion in flight does not count on
any host: `measure` reads a `height` transition at its end and a
`-exact-layout-transition` at the laid-out box, and the motion plays on, so a box
mounted under a parent that is still growing reads its settled size in its first
`resize`. Read a laid-out
size, the screen's included, with `frame`, and size a sheet as a share of the
screen with `navigationDetent="45%"`. Before the first layout both answer
`unavailable` with zeros, as on the web until the page's geometry code loads after
first paint; natively a mount task's `after(1, …)` runs after that layout.
An inline `text` run's `frame` answers its line fragments' viewport bounding box
on the web, Apple, Android, Linux and Windows (on Android, Linux and Windows,
its accepted border-box line rectangles mapped through its paragraph's `frame`
mapping, with `provisional` true while an unrepainted paragraph layout change is
pending; the terminal answers `unavailable`).
`rangeFrame(id, start, end)` reads a UTF-16 caret or range rectangle in a `textarea`
or a plain text `input` (`text`, `search`, `email`, `url`, `tel`) on the web
(Chromium and Firefox when the browser supplies a verified caret rectangle; Safari
answers `unavailable`), Apple, Android, Linux and non-hosted Windows; handle
`unavailable` by falling back to `frame(id)`.
`measure` is also `unavailable` for a box with no single size (an inline run, or
one under `display: none`); on the web while a `keyframes` animation of a font's
weight, stretch or variation settings plays in the box or above it, with no
event when it ends; and, natively, while the tree has a change not yet laid
out or a Mac entry has content regions registered.
Neither is a computed style binding to run every render.
`elementFromPoint(x, y)` names the front-most of the same boxes at a viewport
point by its nearest `id` (`option<string>`), through the same transforms. For a
point read that sees through an overlay, `elementsFromPoint(x, y)` lists every
hit node's own id, front to back, including hit ancestors; id-less nodes are
skipped (except an id-less hit outside its named ancestor's box includes that
ancestor once). `querySelectorAll("[data-paint~=\"accent\"]")` lists the own ids of
mounted, displayed, non-inert nodes bearing the declared `data-paint` word in
tree order. Covered routes and unselected tabs do not answer; a split list
answers with its detail where the host shows them side by side (the web at desktop
widths, and iOS where UIKit's split view shows both columns; over the detail only the
list answers, LLP 1127 D8, and `state window.split` says which shows).
Closed popovers and dialogs do not answer; open ones do. Point reads skip inert
subtrees and use the presenter's placement for open top-layer content. Point reads
also name the front modal dialog or presented route where its native backdrop accepts input,
beneath any later popover. Native sheet chrome outside authored content is
not part of the backdrop. The backdrop's hit region is independent of the
content's clip and pointer events; it never exposes the page or a lower
modal. Both reads run only in actions and give one snapshot. Use `frame(id)`
for each returned id when drawing outlines.
For a drag still built by hand, test the dragged node's visual centre (the middle of
its `frame(id)`, which includes the `translate` the drag gave it), not the
pointer: the box under a lifted card is the card.

SVG uses SVG names. Native SVG geometry has incomplete support for `calc()`,
`min()`, `max()` and `clamp()`, including nested SVG viewports and `<use>`
placement and sizing. Use numeric lengths or percentages there; CSS layout math
on the outer SVG element does not imply support inside its scene.
SVG attribute-only lengths accept user units (unitless), `px`, `in`, `cm`, `mm`,
`pt`, `pc` and `%`: line/linearGradient `x1`/`y1`/`x2`/`y2`, radialGradient
`fx`/`fy`/`fr`, marker `markerWidth`/`markerHeight`/`refX`/`refY`, and each item
of SVG text/tspan `x`/`y`/`dx`/`dy`. A unit or `%` follows its number with no
space (`3px`, not `3 px`). The compiler accepts `3 px`; at runtime, every
target clears the attribute and journals `runtime-svg-length`. Relative units
and function text such as `calc()`, `env()` and `var()` are refused in literals
and literal template parts (LLP 1055.000 D4). Literal concatenations are
checked together; an incomplete fragment that could finish an accepted unit is
left to runtime. Literal choices in conditionals, matches and inlined derives
are checked too. Bound values use the same grammar: an unsupported computed
value clears the attribute and journals `runtime-svg-length` on every target.
Marker `refX` also accepts `left`/`center`/`right`, and `refY` accepts
`top`/`center`/`bottom`; native hosts currently place these keywords at 0.
`foreignObject` renders directly on the web, but draws nothing through SVG `use`.
The compiler warns at a `use` whose unambiguous, unconditional literal target contains
one (`lower-svg-use-foreign-object`). Native hosts refuse `foreignObject` at run
time; for content on every host, position an ordinary box over the `svg`.
An SVG element that renders (all except definitions, filter primitives and
`tspan`) takes `press` and `hover` on the painted shape by `pointer-events`,
takes `focus`, `blur` and `tabindex` on the web, macOS, iOS, tvOS, Linux,
Windows and Android, and any SVG element may set inherited `cursor`
(LLP 1055.000 D17). Shape `hover` works on every pointer host (web, macOS,
iOS, Linux, Windows and Android — on Android under a mouse, a touchpad or a
pen above the screen), and shape `cursor` applies on the web, macOS, Linux,
Windows and Android (as described under `cursor`; iOS, tvOS and the Linux
console ignore `cursor` per LLP 1001). On the web, macOS, iOS, tvOS, Linux,
Windows and Android, focusable SVG elements join Tab order by `tabindex` (and
tvOS remote navigation), accept `focus(id)` and `blur(id)`, activate `press=`
on Enter and Space, show a shape-following focus indicator on native hosts (or
the browser's focus ring on the web) and expose per-shape accessibility
elements; watchOS manifests refuse shape `focus`, `blur` and `tabindex` with
`lower-svg-focus-host` (and at watchOS bake/boot). `role`, `aria-*`, other
handlers and state blocks (`:hover`, `:active`, `:focus-visible`) are refused
on SVG elements: put other `svg`-accepted handlers or a label on `svg`, use a
companion box (such as a legend row) for roles and labels, and drive hover
paint from state set by `hover=`. Canvas 2D calls
live in a data module, and GPU/game surfaces in their optional module. A
hyphenated native tag must be declared by a dependency's `exact.json` `views` or
listed in `app.json`'s `modules`. A string or `{"tag":"map-view"}` declares every host.
For `{"tag":"map-view","hosts":["ios","macos"]}`, bind `page` to `exactPage()`
and place the tag under `if page.platform == "ios" || page.platform == "macos"`.
A view can also use `match page.platform` with indented `case "ios"` and `case "macos"` arms.
Every build checks these guards. Put the guard where the tag is written, including
inside a reusable component. An app module's unknown
attributes pass through unchecked as its props. A package view refuses an attribute
declared as neither a prop nor an event with `lower-native-attr`, apart from standard
box attributes and common module events. A known attribute binds to the module's
box, which takes layout, box and paint rows, handlers, `testId`, `id`, `role`, ARIA,
`disabled` and `inert`; any other known name (`color`, `value`, `command`, `href`) is refused,
so give the module prop another name. A package view's declared non-layout prop
(`exact-camera`'s `object-fit`) goes to the view when written on the tag, even where
the name is a known attribute. Declaring a layout attribute as a view prop is
`bake-view-prop-layout`. A class's rows style only
the box and set no view props; write `object-fit` on the camera tag to configure its
viewfinder. A renamed spelling (`fontSize`) is refused whatever is declared. Do not
turn a missing widget or canvas operation into invented Contract syntax.

In an agent drive or a `*.test.contract` test, `@exact/camera` accepts
`prefer extension camera.picture={"path":"assets/test/card.jpg"}` for a still,
or `prefer extension camera.clip={"path":"assets/test/walk.mp4"}` for a clip.
Both name app assets. A clip is decoded once and loops on the session clock,
from the track's start: `clock +100` advances its frame by 100 ms. The
viewfinder, a package reading the track's picture and `takePhoto` receive
the same frame. On Android a video recording of the track records the clip's
frames too; without a clip it writes a 300 ms fixture. A screenshot sequence follows that clock too. The journal
records the clip's SHA-256, not its frames. Clear either preference with
`=clear` before setting the other; setting both is refused in the journal.
This works on Android, iOS, macOS and web; Linux and Windows have no camera substitute.
For a fixture shared across these hosts use H.264 MP4 and a web browser with
H.264 WebCodecs support. See the [camera package's guide](../packages/camera/test/checklist.md#agent-pictures-and-clips).

On Apple, each package's Swift library loads at its first call, view, picture,
authentication or wake. Permission, preference and foreground updates are kept
until then; they do not load an unused package. A package declaring `"start":
"load"` starts after first pixel. An app's own Swift that imports a package's
Swift module loads that library with the app module. Under the agent,
`state.extensions.<name>.implementation.loaded` reports whether it is mapped
(LLP 1067.000.001).

An app can answer its own data calls in Swift or Kotlin. On Apple, name the
`ExactModule` subclass with `let exactModule` in `modules/apple`. On Android,
define `class exact.app.Module : dev.exact.canvas.ExactModule()` in
`modules/android`. The session owns one instance across Activity recreation.
`native.call` runs a cheap query on main on Apple and on the caller's thread on Android. `native.later` starts on
main and can reply from any thread. Use `context.after` for the session clock
and `context.changed(topic)` for a source that reads `native.watch(topic)`.
On Android, `context.activity` is the activity in front, as a package's
`ExtensionContext.activity` is, for what needs its window (`FLAG_SECURE`,
`screenBrightness`, a screen-capture callback); touch it on main, from `later`.
It is null while no activity exists, and the stopped one while the app is in
the background. A configuration change that remakes the activity drops what
was set on its window (expo/exact#1596).
See the [native module recipe](recipes/native-module.md).

On the web the page module, `modules/web/index.js`, answers. It exports `later(request)` for
`native.later` (the web has no `call`) and may export `connect({ changed, agent, now, replayed })`.
`connect` runs once for each page load, when the browser is idle after first paint. A page
rendered ahead connects it without waiting for the runtime, whatever the route's `activate=`,
so it is where to record a page view or web vitals. `changed(topic)` refreshes
`native.watch(topic)`. A topic announced before the runtime loads is told to the runtime
when it has loaded: the answers watching then are asked again, and an answer asked later
reads the module as it is. `now()` is the page's clock, which starts with the runtime.
Until then it is the time since navigation
([`performance.now()`](https://developer.mozilla.org/en-US/docs/Web/API/Performance/now)),
so it steps back once, when the runtime loads. Under the agent, `connect` runs once the
runtime has loaded, with `agent` true and `now()` the driver's clock.

A press or an edit the reader makes before the runtime loads is kept, and so is the focus's
last arrival, and the runtime dispatches a copy of each once it has loaded: the arrival's
`focus` and `focusin` only while the focus has stayed there. When a waiting row is rebuilt,
the JS runtime replays the act on a unique replacement for the declaration, arms and keyed
rows captured with the act. An edit targets the field even when an ancestor handles the
event. The served control's identity must be unique at capture and agree with its unique
identity at boot. The runtime drops and journals an act when it cannot prove the match.
Browser focus follows a matching control when its label changes. It stays off the
replacement when a queued act on the focused control had an ambiguous or changed identity.
A listener the module adds in `connect` hears the reader's event and then the copy. Where
the browser focused a served `autofocus` field and the reader did nothing after, the runtime
takes that focus back unheard and makes the autofocus again at the reader's viewport, as on
a page the runtime draws: a module that connected after the browser's focus hears only the
runtime's `focus` and `focusin`, and one that heard it hears the runtime's as its copy where
the autofocus lands on the same field. `replayed(event)` is true for the copy of an event
the module heard during or after `connect`, while it is dispatched, and false for every other
event,
so a listener that starts with `if (replayed(event)) return;` takes each act once. Without
the event, `replayed()` says whether such a copy is being dispatched, which is true too for
an event another listener dispatches as it hears the copy. Two copies are the first the module
hears of their act, with `replayed(event)` false: the click that stands for Enter or Space on a
pressable that is not a button, where the module heard a key, and the copy of an act made
before the module connected. Where the runtime starts before the module has connected,
it keeps a copy of each such act and dispatches it once `connect` returns, with
`replayed(event)` false and without running the runtime's own handler again.

Put vendor `.xcframework` bundles beside an Apple native module's Swift files
(`modules/apple`, or its platform-local replacement). The Apple build selects
by platform, device or simulator, and architecture from each bundle's `Info.plist`.
Static libraries are linked into the module. Dynamic frameworks are copied with
their resources into the app's `Frameworks` (`Contents/Frameworks` on macOS) and
signed with the app's identity before the app is signed, in development and
production, including versioned macOS frameworks (`Versions/A`). Their install
names must use `@rpath/<Name>.framework/…`. An xcframework may carry macOS and
iOS slices together: source capture skips the binary bundle, including its
version links. Changing a selected binary requires a new native build. Framework
filenames must be unique across package libraries, module dependencies and the
host runtime (`ExactCore.framework`); a collision fails the build, naming both sources.

Apple native modules can include asset catalogs beside their Swift sources:
`modules/apple/*.xcassets`, or `ios/modules/*.xcassets` / `macos/modules/*.xcassets`
when the app has a platform-local module directory. The local directory replaces
`modules/apple` for that platform; tvOS uses the iOS directory. The Apple build
compiles these catalogs together with its generated assets into the main bundle.
On macOS, a catalog makes the dev build and agent launch the assembled `.app`.
Load custom symbols with `UIImage(named: "donut", in: .main, with: configuration)`
or `NSImage(named: "donut")`; SwiftUI uses `Image("donut", bundle: .main)`.
`symbol:sf/...` still looks up system symbols only. A colour set named
`AccentColor` is the app's accent on Apple hosts (`NSAccentColorName`; the
accent section above). Catalog changes require a
new native build; they are not web assets or live update payloads.

An Icon Composer project is selected explicitly by `host.ios.icon` or
`host.macos.icon` in `app.json`, as an app-relative `.icon` directory; tvOS
does not inherit it. It compiles with the catalogs and replaces the native
raster icon from `icons`, which still supplies the web. See the
[icon inputs in the reference](reference.md) for conflicts and fallback.

An iOS native module that uses `canOpenURL` to check for another app lists
its schemes in `app.json`: `"host": { "ios": { "queriesSchemes":
["comgooglemaps", "waze"] } }`. The build writes `LSApplicationQueriesSchemes`.
List at most 50 schemes, without `:` or `://`; changing the list requires a
native rebuild.

An app that was renamed, or whose name Siri mishears, lists the other names Siri
and App Shortcuts' `${applicationName}` should answer to: `"host": { "ios": {
"alternativeNames": [{ "name": "Oldname", "pronunciationHint": "old name" }] } }`,
and `host.macos.alternativeNames` for the Mac. The build writes
`INAlternativeAppNames`, and copies the iPhone app's into its watch app, which
inherits none and must list the same. At most three; the hint, optional, is
written as the name sounds. Apple admits names based on the app's own or ones its
users commonly call it, never another app's. Changing them requires a native
rebuild.

Write pressed paint and press-in `transition` in an `:active` block.
`-exact-press-opacity` multiplies the node's presented opacity.
`-exact-press-scale` multiplies its presented scale. The host applies these
values while a finger or mouse holds the innermost pressable inside its box.
Sliding off, cancellation or a pan releases it. The agent applies the target at
once, so `"tap row down" "screenshot x.png" "tap up"` shows it. Pressing requires
no runner round trip. Active `color` reaches text that inherits the node's
colour; descendants with their own keep it. On custom nodes, authored feedback
replaces the platform's unsaid press. Under Android's Material look the unsaid press is
the platform's ripple: a wave from the touch, 450 ms to rest while the finger is down
and 375 ms to fade after the lift. In a scroller it starts after 100 ms, so a touch the
scroller takes sooner shows none. Native buttons and native list rows keep
unwritten fields of the platform's highlighted state. Leave feedback unwritten
for the platform default. A press that changes layout uses app state.

`-exact-hit-slop` expands a node's hit area without moving or repainting it.
It takes one to four nonnegative lengths like `padding` and rejects percentages.
`-exact-hit-slop-top` and its siblings set one side. `-exact-hit-slop="12px"` on a 24px icon button takes a tap 12px
outside it. Where boxes overlap, the front one still takes the pointer, slop
and all, so a button written after a slopped one keeps its own box. An
`overflow` other than `visible` on the node or an ancestor clips the slop.
On the Mac a form row drawn as a push button takes a click on its bezel, so
its slop grows from the bezel.
`tap <target>` still aims at the box's middle, and `elementFromPoint` counts the
slop. On iOS and the JS web target, `verify` counts the slop a press can reach.
For example, `-exact-hit-slop="4px 0px"` can give a 36 pt pill the 44 pt tap
height iOS checks. On the web the slop is a positioned pseudo-element, so it reaches from the
padding edge (a border's width comes off it) and a node that says no `position`
becomes `position: relative`. An `image`, `input` or other replaced element
refuses it with `lower-hit-slop`; give it to the box or button that holds one.

On a `text` run inside a paragraph, the slop grows each of the run's line boxes, so a word
set at a tall `line-height` takes a tap in the space between lines. A run with slop lies in
front of the runs without it, as the web's positioned slop does, so it takes a tap on a
plain neighbour's glyphs. Where two runs' slop overlaps, the later run takes the tap; to
send a tap between lines to the nearer line, keep the vertical slop within half the gap.

Haptics are already there (LLP 1077 D14). `-exact-press-haptic` (`selection`,
`impact-light|medium|heavy|soft|rigid`) plays at touch-down without a round
trip, as `-exact-press-scale` does. `haptic("selection" | "impact-…" | "success" |
"warning" | "error")` is a host command an action runs, for example when a
drag crosses a threshold. iOS uses the feedback generators; the web vibrates
where it can; Linux does nothing.

An interface size setting is `rem` plus `setRootFontSize(px)`, CSS's `:root {
font-size }` (LLP 1069.000 D3). Size what should scale in `rem` (text, control
heights, paddings) and what should not in `px`; an action calling
`setRootFontSize(size)` re-lays every `rem` out in its own commit, on every host.
The app's size stands over the host's (the browser's setting, iOS Dynamic Type's
body, 13 on macOS, 16 scaled by Dynamic Type on tvOS, Android's 16 sp scaled
nonlinearly from Android 14, 16 on Linux, and 16 times Windows' Text size
factor), as an author's `html { font-size: 20px }` stands over a browser's
font-size setting; `setRootFontSize("medium")` hands it back, so a
"Default" choice that follows Dynamic Type calls that. Smaller and Larger that
should scale Dynamic Type instead of replacing it are percentages:
`setRootFontSize("87.5%")`, `("125%")`, CSS's percentage of `medium`, so the root
is that share of the host's size and follows it when Dynamic Type or the browser's
setting changes. A size of 0 or less is refused (a literal at compile time, a computed one in `logs`). It is not kept
across a launch: a root `task restore mount` with `after(1, applySize)` sets the
stored size again. Do not multiply a scale factor into every size instead.

Platform facts are reserved sources (`exactViewport`, `exactPage`, `exactDelivery`,
`exactSurface`, `exactCanvasPerformance`, `exactTime`, `exactGeometry`, `exactNativeChain`,
`exactSafeAreaUnsettled`); the bake refuses a declared field the source does not have.
`exactDelivery()` includes the string fields `version` and `buildNumber`: the
installed binary's `EXACT_VERSION` and `EXACT_BUILD_NUMBER` at bake time (defaults
`0.1.0` and `1` only when unset). Over-the-air updates leave them unchanged; an
older bake without them answers `""`. The web JS build uses the same variables
at build time, with `""` for each unset variable. Rust-rendered pages read those
values from the web build, including when the server has neither variable set.
`state.delivery` mirrors them. Its boolean `production` is whether the
installed binary was baked with production trust (`EXACT_UPDATE_TRUST=production`:
Apple's `--release`, `--distribution` and `exact release`, Android's `--bundle`,
`host/web/build.mjs --out`; other builds are development ones unless the variable
is set). It is the answer the runner uses to keep agent mode and development
overrides out of a shipped binary, and an over-the-air update cannot change it.
Gate a developer-only control on it, and gate what that control reads as well, so
a production build never asks for it:
`resource overrides = loadOverrides() when not build.production as shape Overrides`.
`exactDelivery()` also carries `refusedReason` (string, `""` when none) and
`refusedSeq` (number, `0` when unknown or none), reporting a typed, non-leaking
code (`"origin"`, `"network"`, `"signature"`, `"rollback"`, `"bad-bundle"`,
`"incompatible"`, `"corrupt"`, `"storage"`, `"boot"`, or `"refused"`) and the
refused candidate's stream sequence when the last update check or boot selection
was refused; both clear once a subsequent check succeeds or activates.

`exactGeometry(id[, space[, node[, regions]]])` reads a node's geometry from the layout
just committed (LLP 1123 D6). `space` is `"owner"` (the default, the document's outside
every content owner), `"window"`, or `"node"` with the `id` of the node whose border box
is the space; `regions` is `"inactive"` to read the inactive reserved regions too, as
UIKit's `includeInactive` does, or empty. Its declared shape chooses what it reads:
`available`, `generation`, `size`, `frame`, `observations`, `cornerInsets`, `cornerRadii`,
`margins`, `regions`, `scroll`, `keyboard` and `chrome`. `generation` is the number of the
layout the answer reads, 0 before the first. `observations` has an inset set (`top`, `right`,
`bottom`, `left`) per family: `safeArea`, `keyboard`, `keyboardUndocked`,
`safeAreaCorners`, `layoutMargins`, `layoutMarginsCorners`, `readableContent`,
`readableContentCorners`, `readableContentGuide`, `systemMinimumLayoutMargins` and `bar`.
`margins` has the `layoutMargins`, `readableContent` and `readableContentGuide`
rectangles (`x`, `y`, `width`, `height`). `cornerInsets` (an inset set) and `cornerRadii`
(`topLeft`, `topRight`, `bottomRight`, `bottomLeft`) are the box's corner adaptation
insets and concentric corner radii in window points, keyed to the window's edges and
corners even when the owner is scaled, rotated or mirrored in the window. A box in a
presented sheet or popover is measured against that card's corners, any other
against the window's. They are `none` where the host reports no window corners (only
iOS, iPadOS and tvOS 26 and later report them) or where the owner's map into the
window is unknown or cannot be inverted. `scroll` has a scroller's
`adjustedContentInset` (an inset set: UIKit's `adjustedContentInset`, AppKit's
`contentInsets`) and its `frameLayoutGuide` and `contentLayoutGuide` rectangles, all in
its own coordinates; iOS, iPadOS, tvOS and macOS report it, and it is `none` on other
hosts and for a box that is not a scroller. `chrome` has `verticalBarEdge` (`unspecified`,
`leading` or `trailing`, UIKit's preferred edge for the iPhone Duo's vertical bar, shown
or not), `sidebarAvailable` (whether the tab controller's sidebar is available, not
whether it shows), `overscan` and the Mac's `auxiliaryTopLeftArea` and
`auxiliaryTopRightArea`; it is `none` where the host reports none, including outside every
owner on hosts other than macOS. `regions` lists the reserved regions of the node's owner,
or of the document: each has an `id`, a `kind` (`division`, the band along a hinge, or
`occlusion`), a `frame` in the space read, its `margins` and whether it is `active`, as
UIKit gives them: the frame includes the margins unless the window clips the region, as
Split View clips a division region at the window's edge to narrower than its margins; it
is `[]` where the host reserves none and `none` where it has
none to report, as before iOS 27.1. `keyboard` has the box's `guide` (the keyboard's
rectangle while one shows, docked or undocked, and while it is dismissed a rectangle of no
height along the box's bottom), the owner's `occupancy` (the docked keyboard's overlap
with the owner, along its bottom), `docked`, and `near` and `away`, the window edges
(`top`, `right`, `bottom`, `left`, each a `bool`) that the keyboard's
`UITrackingLayoutGuide` is near or away from, which only iOS and iPadOS report and which
are `none` elsewhere; it is `none` where the host has reported nothing of the keyboard.
Declare every field but `available` and `generation` an `option`, along with each family
in `observations`, each rectangle in `margins`, each region's `frame`, and every field of
`keyboard` and `chrome`: each is `none` before the node is laid out and wherever the host
does not have it, and the bake refuses a shape that does not say so. `frame` is the border
box as laid out, before the scroll offsets and transforms above it. In `"window"` it is
placed by the map its host reports of the node's owner, or of the document, into the
window, a rectangle under a scaled sheet scaled with it, and is `none` where the host
reports none (such as outside every owner on iOS, iPadOS and tvOS, or on the terminal); it
is `none` in a `"node"` space in another owner. On the web, `exactGeometry` answers
`available`, `generation`, `size` and `frame` from the browser's drawn border box
(`"owner"` in document coordinates, `"window"` in viewport coordinates, and `"node"`
`none` if that node or an ancestor is transformed) and `none` for every other field. On
the terminal, it answers from the terminal's layout with no owners, `0` safe-area bands
and no native targets. A later layout that changes what it reads answers it again in
a commit of its own, so a branch on it lays out after the layout it read; a chain of such
commits stops after eight, holding the last answer until a layout with another cause, and
a development build alerts `geometry-feedback`. The bake refuses a path from a geometry
fact to what moves the geometry it reads (`bake-geometry-feedback`): any route's
`navigation*` attributes, its bar (its first `header`) and a branch before that header,
the root's tab bar, a toolbar the host places, the system bars, a write of the router's
slot, a popover, a sheet's detents, a picker, full screen, picture in picture or sharing,
a scroll position or snap, `scrollIntoView`, focus, and the window's fitting or
orientation. The path may be direct or run through a branch, a `display` or a class that
hides the node, a `for` key, a derive, a resource, state, a mutation, a child's prop, or
an action that runs without the person: a task's, a sequence's `ended=`, that of an event
the person does not make, such as an image's `load`, or that of a layout event (`resize`,
`intersect`, `reachstart`, `reachend`, `visiblerangechange`, `transformgeometry`), which runs on the fact
whenever the view reads one. An action the person runs, by a press, a key, a scroll or
focus, may read a fact, as a UIKit app chooses a popover or a sheet by its width when a
button is pressed: it runs once per event, so it cannot feed back. A fact may decide
content: sizes, text and which content shows. A report that owes no layout, such as a
band no style reads, reaches the facts at the next layout. `exactNativeChain(id)` answers
the native targets of the owner holding the node `id` names, or the session view's outside
every owner, as `entries`: the owner's controller and each `parent` by `number` from 1, then
the related targets (`presenter`, `session`, `root`, `window` and the rest) by `relation`.
Each has `kinds` (`navigation`, `tab`, `split`, `column`), `id`, `generation`, `frame` (its
bounds in its window) and `insets` (its raw safe area in its own coordinates), the last two
`none` while it is unavailable. It answers `available` false, its `entries` `none`, where the
host reports no native chain (Apple hosts report it; Android, Linux, Windows, the web and the
terminal do not).
`exactSafeAreaUnsettled()` answers `available`, `count`, the boxes the last layout left
unsettled, and `ids`, the `id`s of those that have one.

A TypeScript-only or Rust-module update drops only the plan's replaceable
application source requirements when pairing the plan with its module;
reserved sources, native package sources, and any embedded Rust sources remain
on `app.plan`. Reserved-source results are checked per field against the
installed cohort (dropping or reordering fields is admitted, while reading a
field or type absent from the installed binary is refused and requires a new
binary).

## Viewport, page lifecycle, and surfaces

`exactViewport().displayMode` reads the current CSS display mode on the web.
macOS, Windows and desktop Linux windows report `fullscreen` while the window
is in full screen. When not in full screen, macOS and Windows report
`window-controls-overlay` while the overlay is enabled, and every native host
reports `standalone` otherwise. Declare the string on the
resource's shape. `state.device.displayMode`
reports it too. `prefer display-mode standalone` substitutes it on Apple and
in Chrome, from a page's boot and through a reload, so a test on the web
reaches an app's standalone branch; the browser's own `display-mode` media
query does not change, and Firefox and WebKit refuse the override. This reads the window, not a fullscreen navigation route.
`exactViewport().fullscreen` is a `bool`: `true` while the session's window —
or on the web the document's root element (`document.fullscreenElement ===
document.documentElement`) — holds the full screen `exitFullscreen()` leaves.
A `video` or any other element in full screen leaves it `false`, as do the
browser's own full screen (such as F11) and `prefer display-mode fullscreen`.
`state.device.fullscreen` reports it too. Reported on the web, macOS, Windows
and desktop Linux windows; other hosts, such as iOS, tvOS, Android and headless
or DRM Linux, report `false`. On macOS it is the window's
`.fullScreen` style mask, read at mount and at
`didEnterFullScreen`/`didExitFullScreen`, and `prefer display-mode` leaves it
alone. On the web, entering or leaving full screen delivers `resize` and
`fullscreenchange` as the browser's two events, in whichever order the engine
sends them, and Exact commits each without delay (LLP 1039 D2, D7) — so an app
must not assume `fullscreen` and the viewport's size change in the same commit
on the web. On Windows, in desktop Linux windows on Wayland, and in the windows
Exact's Mac app opens, they change in one commit. A Mac app that puts Exact's
view in a window of its own gets the new size first. An X11 window may commit
`fullscreen` before the window manager resizes it, and its new size after.
`exactViewport().devicePixelRatio` is `option<number>`: display pixels per
logical point, updated when the display scale changes. It is `none` before a
host reports its scale, including a server render and the terminal. It is the
display's ratio; a game's render scale does not change it.
`safeAreaTop`, `safeAreaRight`, `safeAreaBottom` and `safeAreaLeft` are numeric
logical points with the same document-inset meaning as `env(safe-area-inset-*)`:
on native hosts they are the device insets under `viewport-fit="cover"` and `0`
under `auto` (use `var(--exact-safe-area-inset-*)` for container-local chrome
insets; see [Length calculations and safe areas](#length-calculations-and-safe-areas)).
`segments` is a list of rectangles with numeric `x`, `y`, `width` and `height`
fields in the layout viewport's coordinates, ordered by row then column. With
no hinge it contains the whole viewport. Declare the fields your app uses in a
segment shape and `segments: Segment[]` in its viewport shape. Insets and
rectangles update when the host's document geometry changes, in the same commit
as the size a rotation brings.
`keyboardHeight` is how much of the layout viewport the software keyboard covers,
in logical points, before the page avoids it, whatever `interactive-widget` says:
CSS's `env(keyboard-inset-height)`. It is the keyboard's layout guide on iOS (a
dialog sheet's field included, though the page under the sheet is not avoided and
the agent's `layout.env` then says 0), the IME's inset on Android, and on the web
the height of `navigator.virtualKeyboard.boundingRect` where that is above 0 (the
page overlays the keys), else how far the visual viewport falls short of the layout
viewport's bottom. The layout viewport there is the root element's client box
(`document.documentElement.clientHeight`; `innerHeight` grows with a page wider
than the device), and a pinch zoom shrinks the visual viewport with nothing below
it, so the shortfall is what the zoomed visual viewport leaves of that height,
`(clientHeight - visualViewport.height * scale) / scale`, at most
`clientHeight - visualViewport.height - visualViewport.offsetTop`. Under
`resizes-content` without the VirtualKeyboard API Chromium's keys shrink the page
itself (its `height` is the shorter one) and nothing covers it: 0. Safari's keys
shrink only the visual viewport, so there `keyboardHeight` is that shortfall, and
a root that says `resizes-content` takes the visual viewport's height while the
page is unzoomed and the document does not scroll. While Safari's keys are up over
such a root, its tab bar along the bottom is hidden, as the keys cover a tab bar on
iOS, and the box above it ends at the keys; Chromium's resized page keeps the bar
above them. When Safari's keys shorten such a root, the text field that has the
focus is scrolled into view above them, unless it is there already.
`keyboardHeight` is 0 with no keyboard, and
on macOS, desktop Linux and Windows. On a native host it changes in
the commit that shrinks the viewport, so `height + keyboardHeight` holds still
while the keys move; on the web the sum moves with the keys.
To run work once the keys come to rest without subscribing to every frame of `exactViewport()`,
bind `keyboardgeometrychange` on the root `main`. Its action may take
`KeyboardGeometryEvent(height: number)` — the committed overlap `exactViewport().keyboardHeight`
now holds, delivered after the geometry commit so both agree. It fires on iOS and Android API 31+
when the resting overlap changes, and on the web when the overlap changes; keep fallback paths
because a person can type before keys rest, keys may already be up, and desktop hosts emit none.
A drive can synthesize an overlap with `keyboard height <points>` / `keyboard height clear` or
wait for rest on iOS Simulator and Android API 31+ with `await keyboard overlap` /
`await keyboard no overlap`.
With a hardware keyboard iOS still shows a short bar of its own, and this is
its height: a row of the app's own on the keys that suits only a software keyboard
tests a height (`when viewport.keyboardHeight >= 120`). A `row role="toolbar"
toolbarPlacement="keyboard"` at the bottom of the page or of a sheet route sits on
the keys under every `interactive-widget`: a sheet's layout ends at the keys while
its field has the focus, whatever the root says; on the page, `overlays-content`
lifts the toolbar onto them and `resizes-content` ends the page there. Because it lifts
the authored row without painting a full-width strip of its own, author a floating glass
capsule directly inside it (for example a transparent toolbar holding a pill with
`backgroundMaterial="glass"` and `border-radius`). Use `scrollFollowEnd=true` on
the transcript to keep its newest message in view as the keyboard opens if the
reader was already at the end.
On iOS and Android a scroller's `-exact-keyboard-dismiss-padding: <length>` starts the keyboard
following a finger that drags the scroller in an interactive `keyboardDismissMode`
that far above the keys: give a transcript its composer's height, and the keyboard
and the composer go down together under the finger. Unsaid it is 0, as in UIKit and
SwiftUI; the web reads no padding.
Besides `"on-drag"` and `"interactive"`, a scroller's `keyboardDismissMode` takes
`"on-drag-with-accessory"` and `"interactive-with-accessory"`, UIKit's accessory modes
on iOS; Android reads them as `"on-drag"` and `"interactive"`.

`exactViewport().pointer` (`fine`, `coarse`, `none`) and `.hover` (`hover`,
`none`) are CSS's media features for the primary input: the web's media queries;
`fine` and `hover` on macOS, Linux and Windows, and `coarse` and `none` on
Android's touch screen and on a Linux or Windows touch device with no mouse or
touchpad; on iOS `coarse` and `none`, or `fine` and `hover` while an iPad has
a trackpad or mouse attached; `none` and `none` on tvOS and on Android TV.
`exactViewport().anyPointer` (`string[]`, `"coarse"` then `"fine"` for whichever
are present, or `[]`) and `.anyHover` (`"hover"` or `"none"`) are CSS's
`any-pointer` and `any-hover` (LLP 1069.000 D1). On the web they read
`(any-pointer: coarse)`, `(any-pointer: fine)` and `(any-hover: hover)` and
update as those queries change; server rendering uses the desktop or phone
device class, and snapshots refuse both fields. On iPadOS, `anyPointer` keeps
`"coarse"` beside `"fine"` while a trackpad or mouse is attached (`["coarse",
"fine"]` and `"hover"`); a Mac running an iPad app and Mac Catalyst answer
`["fine"]` and `"hover"`. Android reports a mouse or touchpad that is
connected, on phones and tablets; a television answers `[]`, `none` whatever is
attached. Linux (DRM/KMS evdev, Wayland `wl_seat` capabilities, and X11 evdev
or touch events) and Windows (`GetSystemMetrics(SM_DIGITIZER)` /
`SM_MOUSEPRESENT` and `GetPointerDevices`, refreshed on `WM_DEVICECHANGE`)
report touch screens beside mice and touchpads (`["coarse", "fine"]`, `"hover"`)
and touch-only devices (`["coarse"]`, `"none"`). Under the agent each starts at
the device class's reading without probing host hardware. Use
`anyPointer.includes("coarse")` to keep a custom control finger-sized while an
iPad's trackpad comes and goes, as the web's neutral look does with
`any-pointer: coarse`; use `pointer == "coarse"` for primary-input controls such
as a game's on-screen stick (`game/recipes/touch-controls.md`), never by
platform. Under the agent, `prefer pointer coarse` and `prefer hover none`
substitute the primary pair (and the two `any` fields follow when omitted);
`prefer any-pointer <none|coarse|fine|"coarse fine">` and `prefer any-hover
<hover|none>` substitute them separately (refusing combinations that exclude
the primary input). Chrome emulates a touch screen for the primary pair
(`coarse` with `none` and `fine` with `hover`, refusing `pointer none`) and
substitutes `any-pointer` and `any-hover` in the page; the Firefox and WebKit
carriers refuse all four.
`exactViewport().accessibilityTextSize` is true while the person's text size is one
of iOS's accessibility sizes (AX1 to AX5, UIKit's `isAccessibilityCategory`), where
UIKit's own views drop decoration and stack what sat side by side; it is an Exact
fact, not a CSS media feature, read wherever Exact draws with UIKit's metrics (iOS,
iPadOS, tvOS, visionOS, watchOS), and also true on Android at `Configuration.fontScale >= 1.3`, Exact's convention
for Android's large-text range. It reads the system setting independently of any
root font the app authors. It is false on the Mac, Linux, Windows and the web.
`EmptyState` drops its symbol then. Under the agent on iOS, `prefer root-font-size
28` (Dynamic Type's AX1 body) or more sets it. That `prefer` sets only the size of the
text Exact draws: UIKit's own text, a native field's among them, keeps the simulator's
text size. To see a screen at the largest size, as `verify` does, set the simulator's:
`xcrun simctl ui <udid> content_size accessibility-extra-extra-extra-large`. With no
size, `content_size` prints the current one: set it back after.
`exactViewport().screenReader` is a string: `"on"`, `"off"` or `"unknown"`, live
as the system reading changes and refreshed on resume (LLP 1039 D10). Apple reads
VoiceOver; Android reads touch exploration, a proxy for TalkBack or another screen
reader; Windows reads `SPI_GETSCREENREADER`. The web, the terminal, the renderer
and Linux without detection report `"unknown"`. `"off"` means the platform reported
it off; it never means detection was unavailable.
Use this fact to pause disruptive self-updating content, such as rolling text or
auto-advance, never to select a separate reduced UI. Pause on `"on"`, and treat
`"unknown"` as possibly on for optional rotation. Keep the same content accessible
and offer manual advance. Reduced motion is an independent reason to pause.
Declare `screenReader: string` on the viewport shape. The agent's
`prefer screen-reader on|off|unknown` substitutes it;
`state.device.screenReader` reports it even without a resource.
See [a rolling stat](recipes/rolling-stat.md).

`exactViewport().gpuTier` is `low`, `mid` or `high`: how much GPU work a frame can
afford, chosen once before the GPU device is made from what the adapter reports
(a phone GPU of the Adreno 600 class is `low`), else from the screen (a phone-sized
one `low`, a computer's `high`), never from a measured frame time; a phone-sized
screen is never `high`, nor is any iOS or Android device natively. A game's renderer follows it (`Game::quality`); a HUD can
read it to offer a quality setting. A native host answers its GPU module's tier
once the module loads (`high` before it). Under the agent it is `high` from launch, and
`prefer gpu-tier low` substitutes it and remakes each world's renderer at its rung.
`exactPage().platform` identifies the host from the first frame. Declare
`platform: string` or an enum over the following values in the page resource's shape.
The native hosts report
`ios`, `macos`, `tvos`, `watchos`, `android`, `linux` or `windows`.
A browser or server-rendered web page reports `web`, a terminal app reports
`terminal`, and a runner booted without a host reports `headless`. A browser
on an Android phone therefore reports `web`.

`exactPage` answers `visibilityState`, `frozen`, `onLine`, `canShare`,
`canShareFiles` and `canSharePictures` (whether `share(files=…)` takes
`app:/` files and an element's `"#id"`; the web never takes a picture),
`canOpenFiles`, `name` (the window's name: `main` in the app's first window on
every host, a link's `target` in the window it opened, empty in a `_blank` one;
every window runs the root's tasks, so `task t when page.name == "main"` runs
once however many are open), `lang` (the page's language: the resolved strings
table's tag when the app has strings tables, else `app.json`'s `lang`, defaulting to
`"en"`; unlike `exactTime().resolvedLocale`, which is `""` without tables), `dir`
(`"ltr"` or `"rtl"`, the page's writing direction — declare `dir: string` or
`dir: enum<"ltr", "rtl">`; follows the platform's process direction where fixed at
launch, such as macOS, else the resolved strings table's script direction, else
`"ltr"`; `lang` follows `setLocale` and host locale reports, and `dir` follows them
wherever the host does not fix process direction), and `hasFocus` (`document.hasFocus()`: the app's window has the
system's focus; false while another app or window is in front, so an app can
choose an in-window message over a system notification), `persisted` and
`restores` (the back/forward cache: `persisted` is true while the page is put
away, from a `pagehide` with `persisted` until the `pageshow`; `restores`
counts those `pageshow` events, so `task t when page.restores > 0
key=page.restores` runs once for each return, never at launch; a Mac or Windows
window a `keepRunning` close hid is put away, a minimized one only hidden), and
`presented` (below). A reminder that should
open a route uses `showNotification(title="Done", navigate="/thread/42")`
(`@exact/notifications`); its click reaches the navigation root as a warm
`navigate` event or a cold launch location, and without `navigate=` it is
`notificationclick` on the root. Under the agent `state.notifications` lists
each post, and `tap @ref` clicks one. Under the agent each
is the drive's (`prefer has-focus false`; `state.device`). Use dimensions,
media preferences, page facts,
and capability state rather than suffixing files by platform. Preference facts
inform authored policy; the engine does not automatically remove all motion.

`frozen: bool` means the host has entered a lifecycle state in which ordinary
work is subject to stopping until execution resumes. The runner immediately
applies the transitions defined for that fact. Gate a feed with `when not
page.frozen`: its resource or stream goes in the commit that turns `frozen`
true, without waiting for an authored cleanup handler. A sequence stops in that
commit too (LLP 1125 D4). The fact is not itself a process pause, and it is not a
phone or desktop label: `visibilityState` can be hidden while `frozen` stays
false.

On both web targets, the transition into `frozen` also settles physical output
still waiting for presentation, whether it came from a sequence or a standalone
command. Sound plays, haptics, note-ons, MIDI Start, Continue and Timing Clock
are discarded. Sound stops, note-offs, all-notes-off and MIDI Stop are delivered
in order before suspension. Returning does not restore a discarded start.

| Host | `frozen` producer |
|---|---|
| Web (both targets) | Page Lifecycle `freeze`/`resume` on `document`, where fired; false elsewhere |
| Android | Stopped activity without a promoted foreground service carrying a live claim or playing media |
| Linux desktop | Constant false |
| Windows desktop | Constant false |
| iOS and tvOS | Background without active audio eligible for background execution; an idle playback category grants nothing |
| macOS | Constant false |
| watchOS | Constant false: the live watch driver has no page lifecycle producer yet |
| Terminal and render hosts | Constant false |

A browser promises nothing after `hidden`: it may stop or discard a page without
a `freeze` event. False does not promise continued execution. Persist data as it
changes; do not depend on a final asynchronous cleanup. The bake and an agent
launch answer false; `prefer frozen true` substitutes the fact and its defined
transitions, and `prefer frozen false` resumes them. The drive's clock and host
pump continue: timers, replies, hatch callbacks and native announcements can
still run. Qualify process suspension on a real host, outside a drive. See the
[feed recipe](recipes/suspending-feed.md).

`presented: bool` is true from the present of the page's first picture: the
moment a person can first see it, and the moment the animations its first commit
began start, since every host starts a commit's new animations at the present of
the first frame that shows them. Time anything else from it, such as a launch
splash's minimum display time (`task hide when page.presented` running
`after(600, done)`), not from mount: on an Android cold launch the first frame
can reach the screen hundreds of milliseconds after the first commit. It stays
true for the page's world; a dev reload or an activated update starts it false
again, and hiding, freezing or the back/forward cache never clear it. It is true
at the first commit under the agent, headless and in the render host, where
nothing presents; `prefer presented false` holds it false so a drive can watch
what waits on it, and moves no animation. The bake answers false.

Leave navigation presentation to the host first: a root `tablist` becomes UIKit's
tab bar on iOS and a sidebar on macOS, and `navigationPresentation` chooses a
route's presentation. Neither pointer coarseness nor `frozen` identifies a phone.

`exactCanvasPerformance("world")` is an opt-in, read-only metrics resource for
that named canvas. Declare only the fields your HUD needs, each as an option:

```contract
shape Metrics
  frames: option<number>
  cpuEncodeMs: option<number>
  gpuMs: option<number>
component App
  resource metrics = exactCanvasPerformance("world") as shape Metrics
  view
    canvas surface=world
```

A canvas without an active metrics resource does no HUD reporting work. A resource
whose `when` condition is false collects nothing. Snapshots arrive at most
once per second while the canvas is visible, including while it is idle. Before
its first snapshot, after disposal, and for unsupported measurements, fields are `none`. Values
never enter kept answers, world saves, replay or simulation hashes.

Numeric fields are `pixelWidth`, `pixelHeight`, `renderScale`, `devicePixelRatio`,
`effectivePixelRatio`, `samples`, `draws`, `triangles`, `instances`, `frames`,
`fps`, `windowMs`, `lateFrames`, `missedFrames`, `longestGapMs`, `maxFps`,
`cpuTickMs`, `cpuFeedMs`,
`cpuEncodeMs`, `cpuSubmitMs`, `gpuMs`, and each CPU/GPU duration's `MaxMs`
variant (`cpuTickMaxMs`, for example). Durations and gaps are milliseconds;
frame counters cover the sampling window and draw counters describe its latest
submitted frame. `fps` is the submitted-frame count over the monotonic wall time
between snapshots (`windowMs`); an idle window reports zero. The first snapshot
and a window driven by the agent's virtual clock leave FPS unavailable.
`processMemoryBytes`, `gameHeapBytes`, `textureMemoryBytes` and
`geometryMemoryBytes` are optional byte counts. `audioState`, `thermalState`
and `quality` are optional strings; `idle` is an optional boolean. Hosts and
surfaces report only measurements they actually support. The game renderer
reports render dimensions, scale, samples, draw counts, frame pacing, CPU
tick/feed/encode durations, and on every host: `quality`, the resolved rung
(`low`, `mid`, `high`) once a binding resolved it; `maxFps`, the frame cap in
force, `none` when the canvas draws at the display's rate; and `idle`, true
while the canvas asks for no frames until something changes (a world at rest
or paused; `none` under the agent's virtual clock). On Apple and Android,
`thermalState` is the last drawn live frame's `nominal`, `fair`, `serious` or
`critical` (Android moderate is `serious`). It is `none` without a reading in
the snapshot window, and always `none` on the web, Linux and Windows. Memory, in bytes:
`processMemoryBytes` is the process's footprint (`phys_footprint` on Apple, the
resident set on Linux and Android), `none` on the web and Windows;
`gameHeapBytes` is the GPU module's linear memory on the web, the simulation's
and renderer's heap, and `none` natively, where that heap is the process's;
`textureMemoryBytes` counts the delivered textures the renderer holds on the
device, retired ones awaiting compaction included (render targets are not
counted) and `geometryMemoryBytes` the renderer's
vertex and index buffers, on every host once the renderer exists.
`audioState` is a game's audio output where its host gives it one (the web,
Apple, Android, Windows): `running`, `suspended` (hidden, or waiting for a gesture),
`interrupted` (suspended by the host's interruption: a call or alarm on iOS,
the window losing focus on Windows) or `closed` (no device: under the
agent's virtual clock, or not yet opened); `none` on the Linux family and for
a game without audio. `gpuMs` and `gpuMaxMs` are the mean and longest GPU
execution of the window's frames, from the first pass's start to the last
pass's end by GPU timestamps, read back a frame or two late: on Metal natively
(macOS, iOS, tvOS), on the web only where the browser grants
`timestamp-query`, and on the Linux family and Windows where the adapter has
timestamp queries; `none` elsewhere and for a window with no sample. A canvas
writes timestamps only while a plan reads the resource (or the agent's `perf`
is armed). `cpuSubmitMs` and
`cpuSubmitMaxMs` are the mean and longest wall time of the queue submission of
the frames the canvas drew in the window, on every host (on Apple the
submission also schedules the frame's presentation); a frame shared by several
canvases is one submission, which each of them reports. The 16 KiB snapshot limit is separate from the public surface
record's limit.

A GPU HUD can show its last successful publication while its world loads:
`resource hud = exactSurface("world") as shape Hud keep`. Only a successful
live publication is kept; defaults, refused publications and disposal do not
replace it. The saved value stands until the first live publication. A changed
surface name or incompatible declared shape discards it. Removing `keep` starts
from the shape's defaults again. Each kept answer has the data-resource limit
of 256 KiB, including its identity and shape, and shares the bounded launch
cache. Other host facts, including canvas performance, cannot opt in.

`exactSurface(name)` is the host's channel for read-only facts about where
the app is running, not only for a GPU surface's published record. The
terminal host publishes `exactSurface("terminal")` (`mode`, `images`,
`colors`, `log`, which counts the `role="log"` nodes it has seen, and
`printed`, the `id` of that log's last child it wrote to scrollback), and an inline app retires printed entries from it (LLP 1101.001
P1; `apps/harness/terminal.contract` shows the task). Declare its shape
(`resource terminal = exactSurface("terminal") as shape Terminal`); on any
other host it stays unloaded. A new host fact uses this channel before
anyone proposes a new reserved source (LLP 1101.002 §0 P11).

A GPU canvas's record (`canvas surface=world()`, read as `exactSurface("world")`)
carries one host fact beside what its module publishes: `presented`, true once a
complete frame of the canvas's current picture has been handed to the compositor,
on every host. It is false until then, and again after a restore, a restarted
world, a lost GPU device or a new target, until the next such frame. It changes
only at those moments, never per frame. Keep a loader over the canvas until it is
true; a record that says the world is set up is not proof that a frame has
drawn. A module cannot publish a field of that name. A surface may have more
than one live canvas, on two routes at once: each runs a world of its own, and
the record is the first live canvas's.

```contract
shape Table
  presented: bool

component App
  resource table = exactSurface("world") as shape Table
  view
    main width="100%" height="100%"
      canvas surface=world() width="100%" height="100%" position="relative"
        if !table.presented
          text "Setting the table" position="absolute" inset=0 aria-busy=true
```

The terminal's `colors` is the selected output bit depth: `0` (monochrome),
`4` (16 ANSI colours), `8` (256 colours), or `24` (RGB). The host reduces
authored colours to that palette; at zero it emits no foreground/background
colour codes, while preserving bold, underline, italic and reverse-video
focus. Images use alternate text in monochrome, and in colour until the image is decoded:
`[<alt>]`, or `[image]` with no `alt`, faint and on one line, with whitespace shown as a
space, a control character as U+FFFD, and a wide character in two cells. Authors can choose different
content, symbols or emphasis rather than relying on colour alone:

```contract
shape Terminal
  colors: number
component App
  resource terminal = exactSurface("terminal") as shape Terminal
  view
    column
      if terminal.colors == 0
        text "! Attention required" font-weight=700
      else
        text "Attention required" color="#d78700"
```

Interactive and headless CLI runs detect the palette from `TERM` and
`COLORTERM`. Nonempty `NO_COLOR` disables colour (including `NO_COLOR=0`);
empty `NO_COLOR` does not. `TERM=dumb`, `unknown`, an absent terminal type
without a colour hint, and unrecognized terminal types fall back to monochrome.
This is conservative environment detection, not a terminal capability query.
Use `--color auto|never|16|256|truecolor` on any terminal app or `exact-terminal`
to override it (`always` means `truecolor`; `--color=never` also works).
An explicit choice overrides `NO_COLOR`. The `--drive` verbs `print` and
`document` always write text; the selected palette also applies to `.ans`
screenshots. Run once from a shell (`--print`), `auto` writes SGR only to a
terminal, and `never` writes plain text, a picture as its alt text. A Rust
embedder may call `Host::set_colors(ColorDepth::Monochrome)` before starting
the loop or emulator; direct painting and `Vt` otherwise default to RGB for
deterministic tests.

A `text` inside a paragraph can carry `press=` (a `span`'s `onclick`) and
`href=` (an `a`). In the terminal a click on the run runs its
handler; without one (and on every host for `href`) it follows the link: a path naming one of the app's routes is `navigate` on the
navigation root, and an `http`, `https`, `mailto` or `tel` URL leaves the app,
as `openURL` does. An app without routes that wants a run to act in the app
(the LLP reader's cross-references) gives the run `press=`. In a terminal the
mouse is the app's only full screen or while a dialog is open; inline, ⌘-click
on the run's link is the terminal's own.

Localized strings use `t("key", name=value)` and app `strings/<locale>.json`
files. Compile against the files to check keys and placeholders. A top-level `fn` may
call `t()` too: the build checks its body against the tables, and the text it returns
follows the current locale. A language
setting calls `setLocale("de")` (`setLocale("")` for System) in its action; the
choice is kept across launches and read before the first frame. The web JS build
keeps the base table in the entry. When the other tables together reach 4 KiB
gzipped, it fetches each by language. A change takes effect when the table
arrives. A failed change keeps the current language and writes a journal line.
A failed launch fetch uses the base table on an empty shell. A rendered page keeps its
text and direction until the client has both a usable table and the rendered answers.
The head requests the chosen table alongside the entry. If the translation stalls, a client-only
page with its entry loaded shows the default language five seconds after launch and switches
when the reader’s language arrives. A rendered page reveals its existing text at the same
deadline, even while its checkpoint is pending. The journal records the wanted language, the
language on screen and the reason for a fallback. A failed checkpoint or missing table for the rendered language can retry
when the reader activates the page or reconnects. Formatting
functions accept a narrow set of literal formats; app wording is an app `fn`.
On Apple platforms the tables are the bundle's localizations, base first, so the
system's own words follow the table it picks. On the Mac a direction you leave
unsaid is AppKit's process direction: an Arabic table on an English Mac leaves
the window and panes left to right, and `state` reports `language.dir` as `ltr`.
Set `host.macos.layoutDirection: "rtl"` in `app.json` to mirror the whole window,
including the split view, toolbar and sidebar, even with an English table.
Omission or `"auto"` keeps AppKit's direction; a launch argument naming either
`AppleTextDirection` or `NSForceRightToLeftWritingDirection` takes precedence.
Elsewhere the direction is the table's. On iOS a language change also turns the
navigation bar's Back, the tab bar's order and each sheet Exact presents with the
document's direction, and mirrors a grouped list, keeping its scroll position. The embedder's window and other sessions keep their own
direction. A `direction` you write
wins on every host. `language.dir` is the layout direction: on the Mac, text
under no written `direction` takes each paragraph's base direction from its
first letter, as an `NSTextField` does, so an Arabic sentence in a left-to-right
window keeps its full stop at its own end and stays aligned to the start.
Writing `direction` fixes the base of all text under it, so do not write it to
move a full stop (Markdown text keeps the layout direction). Because the Apple
binary lists its languages, adding or dropping a table other than an app's only
one is a new binary there; editing a translation still ships as an update.

### Folds on iOS

`exactViewport().devicePosture` and the viewport segments are the web's
([foldables](recipes/foldables.md)). On the iOS 27.1 simulator UIKit moves an alert
(an `alertdialog` with text) off the hinge whichever way the phone is folded, and a page
or form sheet (a sheet route or a modal `dialog`) when it is folded like a book, the
hinge down the screen: an alert to the middle of the left segment and a page or form
sheet to that segment, its right edge about 12 points into the band (measured in
left-to-right text). Folded like a laptop, the hinge across the screen, an alert moves
to the bottom segment, while a page or form sheet still spans the hinge. The tab bar
stays clear of the hinge either way. [Apple's adaptive-layout
talk](https://developer.apple.com/videos/play/tech-talks/111463/) says instead that
alerts move to the trailing side when the phone is folded like a book and can move to
the top when it is folded like a laptop, and that action sheets, menus and popovers move
clear too, which was not measured.

A route moved off a window edge is padded there only for the part of the inset its box
does not clear. Folded like a laptop, a route on the bottom segment still reads the whole
top inset as `var(--exact-safe-area-inset-top)`.

On an iOS simulator the driver's `fold` returns once the app has taken the pose:
UIKit's angle, the display, the viewport's size and the segments. A `layout` right after
it reads the new segments. If the app has not taken the pose within 5 s, the reply says
`settled: false` with the reason `hinge`, and a test's `fold` step fails.

## Inspection and testing

The native agent's `tree` includes declared SVG geometry in each shape's
`props`: a circle's `cx`, `cy` and `r`, an ellipse's radii, and a rectangle's
position, size and radii. These are model values, not animation samples.
Lengths in user units are numbers, including resolved font-relative lengths.
Percentages, viewport lengths and unresolved `calc()` and `env()` values
remain CSS text. `layout <target>` includes the same properties.

On Apple development builds, an `iframe`'s web content is inspectable from
Safari's Develop menu. Enable Safari's web developer features, launch the app,
and select its web view under Develop. This inspects the embedded page; use the
agent operations below for Exact's native tree. Production builds
(`EXACT_UPDATE_TRUST=production`), `exact release`, and IPA archives leave
web-view inspection disabled.

An Apple build's dev menu (a four-finger tap, or ⌘D on a hardware keyboard or a simulator's; on a Mac, Develop › App Info…, ⌘D, in a development build: a Mac build with production trust, `EXACT_UPDATE_TRUST=production`, or made by `exact release` has no Develop menu and takes none of its chords unless it is built or launched with `EXACT_DEV_MENU=1`, or a person runs `defaults write <bundle id> ExactDevMenu -bool YES` and the build did not say `0`; an iOS build, a release one too, has the menu unless it is built or launched with `EXACT_DEV_MENU=0`, LLP 1115 D9) uses a native grouped navigation sheet on iOS. Project commands and diagnostics have full-width rows; Build Information opens a separate, selectable text screen. On macOS, App Info opens with the
build it is in: the app and version, when and (in development builds) where it
was built, with which Xcode, the Exact commit and the app's own (with branch and
a dirty flag), the build kind, the device, and the app's release notes.
`host/apple/build.mjs` stamps these into the bundle's Info.plist on every build,
`--archive` included: development builds record the build machine's hostname,
while release and distributed builds retain the commit metadata and omit the
hostname. When `SOURCE_DATE_EPOCH` is set (a non-negative whole number of
seconds since the Unix epoch), it is the recorded build time; another value
fails the build. Release notes are `release-notes.md` beside `app.contract`:
UTF-8 text, shown as written, up to 16 KB; no file, no section. A deploy script
that publishes the build under a revision sets `EXACT_DISTRIBUTION_REVISION` for
the build to show it; release and distributed builds refuse an absolute path or
`file:` URL. Copy (iOS and macOS) takes all of it as text.

On iOS, the developer menu's **Frame Health** row opens a native card in a window of its
own above the app's, so above every sheet, alert and cover, whichever opened first, and
in the app's appearance; the Mac's Develop menu has the same item. Row and item are
checked while the card shows, and follow it when it closes itself. The card starts hidden
and takes the touches within its bounds: drag it from anywhere, even past the window's
edges, and on release it springs to the point along the edges of an area 8 points inside
the window, past the safe area and above any keyboard, that is nearest where it would
stop sliding at a constant 2,000 points/s²: a gentle release stays by the nearest edge,
and a fling reaches another. Accessibility actions move it to an edge, keeping its position
along the other axis. Close, at its top left, or the checked **Frame Health** dismisses
it. On iOS, Minimize, beside Close, leaves a small status and frame rate at the same edge,
8 points below the status bar, while measurement continues; tap it to restore the card.
In a screen corner, the small status moves along the edge until its corner keeps 8 points
from the screen's. Dragging and accessibility actions move either form, and rotation and
keyboard changes keep it within the window. Touches outside the visible form reach the app. LLP 1079.000 §7.2 describes its rows: Live, Paused
or Idle; the requested rate and any system limit; frame rate
and missed frames for the last 0.5 s and 5 s; pacing; and charts of frame rate and
frame time, or a table of work time, late frames, maximum frame time and pacing
changes. A tap on a chart expands it; a tap on the title defines each figure; Share,
at its top right, opens the system's share sheet at once with one Markdown text: the
summary, then the agent report (two where the card measures the screen, the screen's and
Exact's frames'). On the Mac the picker offers Copy first. The card states no pass or fail of its own;
Details, at the end of the line under the header, swaps the figures and charts for
`perf frames health`'s three results over the last 5 s with their reasons and the counts
behind them, in rows that scroll within the card; Done in its place returns. These are timing proxies; actual presentation and
native-only animation cadence are unmeasured. While the card is shown, bounded hitch
capture also records matching asynchronous owner and apply timestamps. Idle time never
becomes a frame time.

The card's charts take each frame and show the last 30 seconds: the frame rate's moving
average over the last half second against the request, and each frame's frame time and
work, the longest in each tenth of a second, against that frame's deadline. Within a run
of frames the lines reach across tenths of a second without frames; an idle app, a pause
and a reset leave gaps. The charts start no display link and store no file. Measuring
Exact's frames, they take the frames the app's clock already runs and move with the time
on a tenth-of-a-second timer of their own, which stops once their newest mark has left
them. Their figures update every half second, and at once when the source stops, on the
existing bounded publication pass in common run-loop modes, so touch tracking does not
suspend them. Measuring the screen, the charts take every UI update and glide on Core
Animation, and the card reads on a half-second timer of its own in place of
publications, which stops as it hides. The reader creates no display link, reads nothing
while the card is hidden, paused or detached, and keeps at most 60 half-second samples;
the first read after a pause covers the paused span. During native scrolling, a card
measuring Exact's frames stays on the app callback source; in development builds on iOS
18 and later the separate experimental scroll source reaches `perf frames` and the
report.

`perf frames health` exposes the metrics. `state.frameHealthUI` contains only the
card's visibility and window-local bounds, marked as host controls outside app nodes.
On iOS 18 and later the card's face shows every UI update of the app on its screen, how
much of each window's time the main thread was held up past one refresh, and its longest
hold-up, which it measures only while it shows; `perf frames` reports Exact's own frames
(LLP 1079.000 §7.4).
Embedders opt in by passing a host view as `DevMenu.install`'s `frameHealthContainer`;
`--embed`'s composition names the `ExactFrameHealth` product and its installer unless the
app turns frame health off.

`app.json` may set `"frame_health": { "mode": "off" }` or `"core"`. Without a mode, a
build with development trust collects from launch, and a production bake on demand:
only while the card shows, and while it is hidden every collection hook returns at
its first check. `"core"` collects from launch in any build. `"off"` never collects and
leaves frame health out of every build, a development one too: the app links none of the
collectors, the card or the reports, and the agent's `perf frames health`, `report`,
`capture` and `track` answer `collection-disabled`. Where collection is off, the developer
menu's row reads **Frame Health Disabled**, dimmed, and a tap on it names the setting and
says to remove it; on the Mac, choosing the item does. The core has fixed
storage for up to 16 collectors per UI thread and does no per-callback allocation;
these bounds do not substitute for measuring whole-hook overhead on real devices.

### Expo Observe

An app turns Expo Observe on in `app.json` with `"launch": ["observe"]` and
`moduleConfig.observe`, as the [Expo Observe recipe](recipes/observe.md)
shows. `projectId` is the app's EAS project ID, the ID that
`extra.eas.projectId` holds for EAS builds. Observe has parts for Apple
platforms, Android, Linux and the web, and none for Windows: an app that
declares Windows or builds for it stops with `app.json launch: observe has no
windows launch part`. The watch app configured by `app.json`'s `watch` field
links no launch parts, so it sends no Observe data. These settings are optional:

- `endpoint`: the server that receives the data. The default is
  `https://o.expo.dev`.
- `environment`: the environment that Observe files the data under. The
  default is `development` in a development build and `production` otherwise.
- `sampleRate`: the part of installs that send data, from 0 to 1. Each install
  is in the sample or out of it. An install out of the sample sends only
  feedback.
- `dispatchingEnabled`: `false` sends nothing.
- `dispatchInDebug`: a development build sends nothing unless this is `true`.

Observe groups the data by app version and build number. An iOS or Android
build reports the `EXACT_VERSION` and `EXACT_BUILD_NUMBER` it was built with
(`0.1.0` and `1` when they are not set).
Linux and the web report `app.json`'s `version` and no build number.

Exact keeps the data on the device and sends it 5 seconds after the first row
it queues. It also sends at once when the app leaves the foreground: when it
resigns active or goes to the background on iOS and tvOS, when it hides on
macOS, and when the page hides on Android and the web. Linux has no such
trigger.

Observe drops a record that breaks its rules and still answers 200, so check
what arrived with `npx eas-cli observe:metrics-summary` and
`npx eas-cli observe:events`. Pass each one `--project-id` with the
`projectId` above; without it, they read `extra.eas.projectId` from the app's
Expo config (`app.config.js`, else `app.json`). `observe:metrics-summary`
shows Android and iOS, and the other Apple platforms with `--platform apple`;
it has no Linux or web rows. Bare `observe:events` lists each event name with
its count; `observe:events <name>` lists that event's records.

Exact sends these metrics:

| Metric | From | To |
| --- | --- | --- |
| `expo.app_startup.cold_launch_time`, `expo.app_startup.warm_launch_time` | process start | the end of launch: `didFinishLaunching` on Apple platforms, the host's start on Android, the display's opening on Linux |
| `expo.app_startup.ttr` | the end of launch (on the web, the page's activation) | the first frame on screen |
| `expo.app_startup.tti` | the end of launch (on the web, the page's activation) | the first frame where nothing on screen is loading |
| `expo.navigation.cold_ttr`, `expo.navigation.warm_ttr`, `expo.navigation.tti` | the input or the commit that changed the route | the new screen's first frame (`ttr`), or its first frame where nothing is loading (`tti`) |
| `expo.updates.download_time` (Apple platforms) | the first file request | the staged update |

`expo.navigation.tti` comes only with `cold_ttr`. A screen that showed before,
for example after Back or on a tab that the person saw before, has no `tti`.

Time to interactive ends at the first frame where nothing on screen is
loading. Exact counts these as loading:

- a resource that shows its placeholder (its `else`), until its answer
  arrives;
- a stream, until its first message;
- an `after(ms)` task with `ms` of 1000 or less, until it runs;
- images, a canvas or SVG that the host still draws;
- an element with `aria-busy="true"`.

A refresh of a resource that already shows an answer does not delay time to
interactive, and neither does a mutation that the app sends.

An action sends the app's own data with these commands:

- `observe(name)`, `observe(name, Attributes(...))` or
  `observe(name, Attributes(...), severity)` sends an event. A severity needs
  the attributes before it. The severity is `trace`, `debug`, `info` (the
  default), `warn`, `error` or `fatal`.
- `observeAttributes(Attributes(...))` sets the attributes that each later
  event, feedback and metric carries. On Apple platforms,
  `expo.updates.download_time` omits these attributes. Each call replaces
  the whole set.
- `observeError(message, type)` reports an error. Only the message is
  necessary. An error does not carry the attributes that `observeAttributes`
  set.
- `observeFeedback(id, message, rating, min, max, Attributes(...))` sends
  feedback that the person wrote. The `id` says where the app asked for it.
  The rating, its scale and the attributes are optional. The app draws the
  form.

Observe's rules apply:

- An event name has 1 to 256 characters and does not start with `expo.`.
- Exact drops attribute keys that start with `expo.`, and the keys
  `session.id` and `event.name`. It keeps up to 128 attributes.
- Feedback needs an `id` that is not blank, and a message or a rating. A
  rating is a whole number on its scale. The scale's ends are whole numbers,
  with 0 ≤ min < max ≤ 10. Without a scale, the rating is from 0 to 10. Exact
  cuts the message to 4096 characters.
- Exact drops feedback that breaks a rule, and writes a line on stderr (on the
  web, in the console).

Feedback can hold personal data. Declare it in the iOS privacy manifest
(`NSPrivacyCollectedDataTypeOtherUserContent`), in the App Store privacy label
and in the Google Play Data safety form.

The hosts differ in these ways:

- Android and Linux send no navigation metrics.
- Android does not report battery or connectivity data.
- Crash capture records:
  - on iOS and macOS, fatal signals, Rust panics and MetricKit's crash
    diagnostics;
  - on tvOS and the iOS simulator, fatal signals and Rust panics;
  - on Android, Rust panics, uncaught Kotlin and Java exceptions and, on
    Android 11 and later, fatal native signals;
  - on Linux, Rust panics only.
- The web sends no crashes. It reports an uncaught error or an unhandled
  promise rejection as an error whose `expo.error.source` is `global`.

`modules/observe/README.md` tells how each host stores, samples and sends the
data.

### Startup marks of any build: `EXACT_OBSERVE_LOG=1`

An Apple app launched with `EXACT_OBSERVE_LOG=1` prints its startup measurement to stderr once launch
has settled, in a release build too. The `observe: startup` line has the launch type (`cold`,
`warm`), how the first tree booted (`baked`), how time to interactive ended, Observe's metrics, and each
mark in ms from process start (`main`, `didFinishLaunching`, `boot`, `commit`, `present`, `interactive`
…). The metrics are `timeToFirstRender` (the first vsync after the first tree's commit) and
`timeToInteractive`, both from `didFinishLaunching`, and `coldLaunchTime` or `warmLaunchTime`.
Time to interactive covers the native tree only, so an app with a GPU canvas (a game, a painted
surface) also prints `observe: world <ms>` once, when the canvas's first frame reaches the screen:
the `world` mark, in ms from process start like the startup line's marks. It may come before or after
the startup line. A tool that captures the screen should wait for it when the app draws a canvas. On a
simulator, give the variable to the app through `simctl`'s prefix and read its console:

```sh
SIMCTL_CHILD_EXACT_OBSERVE_LOG=1 xcrun simctl launch --console-pty <udid> <bundle id>
```

On macOS, set it in the executable's environment. The painted hosts (Linux) print a line of their own
marks under it. These are the host's clocks, in process: quick to repeat when comparing two builds, but
no screen's measurement (a video, `XCTApplicationLaunchMetric`). A simulator's numbers move by about
10 ms between batches with the Mac's load, so compare builds in interleaved rounds of several launches.

### Compact frame-health reports on physical devices

Run an Apple app on a connected phone with `bun host/apple/build.mjs --device --run`.
Open the four-finger menu and choose **Frame Health**, which in a production bake starts
collection, reproduce the hitch, then tap Share on the card; the share sheet takes
one Markdown text: the card's status, the summary, then a section on the agent reports
that says how they relate, with each JSON report in a `json` block under a heading that
names it, such as "All screen updates (`ui-update`)".
Exact creates no report file or automatic upload. A person can send
that text to an agent. The system share destination controls any storage it creates.
On iOS 18 and later the card measures the screen, and the text holds two reports, the
screen's (`ui-update`) and Exact's frames' (`exact-app-display-link`), each within
4 KB. The screen's has no frame times; an app drawn by
GPU surfaces, whose canvases Exact's frame clock ticks, has its frame times and their
work in Exact's, its GPU execution and presentation unobserved.

For controlled device checks, `scripts/fixtures/frame-health-app` is a minimal fixture:
one Start/Stop button, one moving canvas tile and 32 static rows. It starts paused;
the drawing function asks for another frame only while running. There are no app
resources, storage/network grants, widgets or content assets; the only image is
the required app icon. It reuses the Canvas Gallery native host with its own source. Build it without
installing or launching it on the phone:

```sh
EXACT_APP_DIR="$PWD/scripts/fixtures/frame-health-app" bun host/apple/build.mjs canvas-gallery-apple --device --phone "<phone name or UDID>" --no-install
```

The development build supports the experimental scroll observer. Use matching
optimized collector-on/off archives for overhead comparisons; development sampling
is excluded from production-overhead results. The prepared pair uses optimized Swift
and Rust `host-dev`; full production LTO is a separate configuration. The fixture
requires iOS 27.0 or later.

Each source retains its latest 16 timing events in fixed memory. A report includes
only events from the last 120 seconds. A burst can overwrite the ring sooner; the
report names overwrite, expiry and byte-budget omissions separately. Hiding the card
stops detail capture unless an agent lease still owns it. Reload
preserves retained evidence and advances the generation; explicit clear or session
teardown removes it. The core creates no expiry timer, extra display link, stack
sampling, screenshots or log collection. The optional scroll observer is described below.

An attached agent can use the existing device carrier (`ios --device`, optionally
`--phone <name|udid>`), or a simulator, with `--timing platform` or, on the
simulator, `--live` ([reference](reference.md#inspect-work-and-native-presentation)).
Once a `clock` operation has taken the agent's clock, a capture stays paused
(`virtual-clock`). A collector that collects on demand (`ExactFrameHealthMode` is
`demand`) is started by `capture start` and `track start` as by the card's showing, in
a new generation, and stops when their lease ends or they stop, unless the card shows;
between leases `perf frames health` reads nothing (`collection-disabled`). Where
collection is off, both are refused with `collection-disabled`. A drive runs these
operations
(`sky` is a canvas):

```text
perf frames capture start 60000
perf frames health
perf frames health during "tap sky drag 0 -100 over 500"
perf frames report
perf frames capture stop
perf frames capture clear
perf frames live 5000
```

While the lease holds, an input's landing is allowed and takes nothing: its
answers land on the platform's clock. Every other `clock` operation is refused,
and `perf frames live` takes a lease of its own, so it comes after `capture
stop`. The `scroll` source (`health scroll`, `report scroll`) reads native
scrolling. On iOS, an agent's drag without real touches moves a list's offset
over the requested `over` duration, allowing intermediate frames to be observed.
The recognized drag does not start the native-scroll observer, which relies on
UIKit's dragging lifecycle. Without an observed native drag, the source answers
`native-scroll-unobserved`.

A capture lease lasts 1–120000 ms, default 60000. The card and the agent
lease own capture independently. Existing callbacks, applies and reads check expiry;
an idle app gets no expiry wakeup. Power/thermal notification observers can remain until that next
check. Reports bypass the legacy sampler and cost at most 4 KB (4000 UTF-8 bytes,
including the agent carrier's newline). There is one encoder in flight per process;
agent reports are admitted once per 15 seconds. Encoding runs on a utility queue after
a bounded main-thread copy. Repeated busy/rate-limited requests receive small refusal
packets. No report is automatically persisted, queued for retry or sent periodically.

A report covers one source. The default selects the source with the most recent
retained hitch; `report app` or `report scroll` selects explicitly. `source` identifies
it, `otherSources` names retained evidence in other sources, and `selection` says how
to get another: an agent's request, or, for a report the card's Share gave, the
report beside it. Counts and generations
belong to their named source. Forwarded apply context does not count an app apply or
its deadline again as a native-scroll event.

`perf frames health [app|scroll]` reads `exact.frame-health.metrics/2` without starting
the legacy sampler. It reports frames as LLP 1079.000 §4.6 defines them: a display-link
callback that started frame work is a frame, and one held by earlier work in flight, or
with no frame work due, is not. `frames` gives callbacks, held callbacks, frame
intervals, their total time and rate, frame-time median, p99 and maximum bounds, pacing
and schedule changes, intervals across a schedule change, callbacks whose timestamp went
backwards (`outOfOrder`; each ends a run), and the requested slots and missed frames on
the requested-rate grid.
`work` gives one record per frame, from its timestamp until its callback returned and the
owner work it sent had landed, with late frames (finished after `targetTimestamp`),
median, p99 and maximum bounds, and the frames whose work is still in flight (`pending`)
and already past their deadline (`overdue`). Where the deadline carries no information,
as on the iOS simulator, `late` and `overdue` are null and `latenessUnknown` says why.
The cursor carries the frame-time and work bins. The reply also carries requested
and scheduled periods, coverage, generation and an explicit cursor. Send that cursor
unchanged as `cursor` in a subsequent health request to read a delta. A
producer/generation mismatch, malformed cursor or impossible histogram population
returns `baseline-required`; retry without it. Read timestamps differ from the
timestamps through which intervals and work are finalized. Each completed interval or
work record enters the next finalized window, even if it began before that window's
initial read. Never subtract lifetime maxima or assume a wall-time clipping rule.

`assessments` judges the same window under `exact-frame-health-policy/2`, with one
result for each question and no overall pass:

| Assessment | Question | Decided from |
|---|---|---|
| `cadence` | Did frames keep to the platform's schedule? | `frameIntervals` and `skippedRefreshes`, the scheduled periods frame intervals spanned beyond each interval's first; `lateFrames`, work that finished after its frame's `targetTimestamp`, and `overdueFrames`, work still in flight past it; `unclassifiedIntervals`, frame intervals across a schedule change, which have no refresh count |
| `target` | Did frames arrive at the requested rate? | `requestedSlots` and `missedFrames` on a grid at the requested period (spatial motion and canvases ask for the display's maximum, paint-only motion for 60 Hz); `restrictedIntervals`, frame intervals with either end scheduled more than 0.1 ms slower than the request that governed it. `context` lists conditions at the read (`simulator`, `low-power-mode`, `thermal-serious`, `thermal-critical`) without naming them as the cause |
| `contentLatency` | Did content appear when it was meant to? | Unobserved on Apple |

Each result is one of `fail`, `restricted`, `proxy-pass`, `insufficient-evidence` or
`not-applicable`, and `reason` names the predicate that decided it. An observed
skipped refresh, late frame (or frame still in flight past its deadline) or missed
frame is `fail` even when the rest of the window is unobserved; a restricted schedule
makes `target` `restricted` instead. `proxy-pass` means frames kept to schedule; it is
never a presentation pass, and without presentation feedback target delivery is at
best `insufficient-evidence` (`presentation-unobserved`). Other insufficient reasons
are `virtual-clock`, the collector's unavailable code (`collection-disabled`,
`collector-capacity`, `wrong-thread`), `schedule-unknown` (the scroll source),
`no-frame-intervals`, `no-callbacks` (the source runs but sent none in the window),
`stale` (the source runs but has sent no callback for over a second, as through a
blocked main thread; `status` is `stale` too), `out-of-order` (a callback's timestamp
went backwards and ended a run), `schedule-changed` (an interval across a schedule
change has no single period, so no refresh count; it counts in the window where it
finalizes) and `simulator-deadlines`. The iOS simulator dispatches display-link
callbacks after their own `targetTimestamp`, so there lateness is unknown and only
skipped refreshes can fail cadence. `not-applicable` is `idle`, or for `target`,
`no-rate-request`: timers and frame tasks run at the platform's default rate without a
request, so they have a schedule to keep but no requested rate.

Frame times and work times use 64 saturating 32-bit bins: 48 of 500000 ns over [0,24
ms), 15 doubling tails from 24 ms, and an open last bin. Quantiles are half-open
bounds; a null upper endpoint means the open bin, and null quantiles mean no samples
or invalid distribution accounting. Saturation is explicit. `histogram.valid`
describes accounting, not health. All metric responses fit the same 4000-byte wire
envelope.

Apple `perf frames live <1–30000 ms>` takes a bounded capture lease, reads its
baseline once the lease holds, waits in the driver, then reads a cursor delta and
releases its lease. During that lease the host refuses
all virtual-clock requests, including implicit takeover from held-clock operations.
Use real input. Platform timing now preserves frame tasks, timer wakeups, async fills
and macOS ordinary-wheel/reorder timing; frozen-clock agents retain their deterministic path.
Media, permissions, context-menu adapters, touch diagnostics and appearance overrides
can still differ under an agent. Qualification uses a normally running app or an
audited journey; these clock changes do not certify every agent workload. Plain frame
reads under platform timing use the bounded metrics path. Plan-site `perf <target>`
can enable its requested counters without starting the old frame sampler.

On Android (`agent.mjs android`), the same operations read the reader's own frames in the
same formats, from two sources: `app` (`exact-app-choreographer`), each Choreographer turn
on exact2's thread, whose work runs from its vsync until the main thread has ingested what
it published, against Choreographer's deadline (Android 13 and later; before it the next
vsync), where a turn whose stream waits behind eight others has its work lost and counted
(`work.lost`, which keeps cadence from passing); and `window` (`android-frame-metrics`), the window's `FrameMetrics`, whose frames
have work against their `DEADLINE` (Android 12 and later) and no frame times, as the
screen's source on iOS has none. `health window` and `report window` name the second;
`scroll` is refused there, since the reader's scrolling is the window's. Neither observes
presentation, and a GPU canvas's `SurfaceView` is outside the window. A drive owns the
clock, so a frame is virtual until `perf frames capture start` lends the display the clock
for its lease: meanwhile a `clock` request is refused (an input's landing is not), and the
capture's replies carry `clock`, from which the driver goes on once `capture stop` or the
lease's end returns it. `perf frames live <1–30000 ms>` is such a lease, which reads both
sources from its start to its end. `perf frames track` answers unavailable. Only a driver's launch collects.

### A scroller's offset per frame: `perf frames track`

`perf frames track start <node> [1–120000 ms]` leases a scroll track on one node's native scroller (default
30000 ms). `perf frames track read` returns what it recorded, and `perf frames track stop` reads the rest and
releases it. The format is `exact.frame-health.track/1`. A fling's top hits and prepends are counted from it, which
the bounded metrics and reports don't carry.

- **Where its rows come from:** each row is one committed offset change, recorded in the host's existing scroll
  callback: iOS `scrollViewDidScroll`, or the Mac clip's bounds change. The track adds no display link, timer or
  observer, so a tracked fling is scheduled as an untracked one is.
- **At rest:** a still scroller writes no rows. On the Mac, a bounds change that leaves the origin where it was (a
  resize at rest, including the first after `start`, whose origin is the baseline) writes none either.
- **A bounded read:** like `perf frames health`, `report` and `capture`, a track request never waits for a slice in
  flight to land. `perf frames track start <view id>` sends only the track request. A testId is resolved with one
  `tree` first, which does land slices in flight, so resolve it before the glide, or start with the id `tree`
  lists to start or replace a track mid-glide.
- **Several rows in one frame:** a frame can write more than one row when the host also moves the offset in it (a
  prepend's anchor correction). These are separate offsets, and their short intervals aren't frames.
- **Leases:** one track a session. A second `start` replaces the first (its unread rows go, and the reply says
  `replaced: true`). A `start` that fails (`no-scroller`, a bad lease) leaves the current track as it was.
- **Where it may be leased:** exactly where `perf frames capture` may: frame health enabled (a development build
  by default, or `"core"`) and no virtual clock. An agent cannot attach to a production bake. Elsewhere it answers
  `available: false` with capture's reason.
- **Memory:** 4096 rows of 16 bytes, allocated at `start` and freed by the read that ends a stopped track, a
  replacing `start`, a reload or clock change, the session's teardown, or, once the lease ends, the next track
  request (or, while the track is still recording, the next feed). No timer ends it.
- **Reads:** each reply fits 4000 bytes with the carrier's newline. It holds the oldest unread rows that fit; `more`
  says there are others, and `cursor` (a row count, as a decimal string) continues from where it stopped. A read
  with no cursor is from row 0, the track's first. The driver keeps each session's cursor, so consecutive `read`s
  don't repeat rows, and starts again from 0 after a successful `start`.
- **Cursors:** the driver keeps one cursor per app session it drives (`s.session`), so switching sessions doesn't
  carry a cursor across.
- **Stop and ends:** `stop` freezes the track: no row is written after it. Its reply is the first page of what is
  left (`stopped: true`, `more` if there is more), the rest is read by cursor, and the read that answers
  `more: false` releases the ring. A frozen track nobody reads to the end is released when its lease ends or a new
  `start` replaces it. The driver's `stop` reads to the end and joins every page. A
  read after the lease ended answers `track: false, reason: no-track`; the driver says so instead of returning a
  partial page.
- **Malformed nodes:** a node id that names no view (negative, too large, not an integer) is refused as
  `no-scroller` and leaves the current track.
- **`dropped`:** the rows the ring overwrote before the read reached them, which happens past 4096 unread rows.

| Field | Meaning |
|---|---|
| `t_us` | Arrival of the scroll callback, `CACurrentMediaTime`, microseconds since `start` |
| `interval_us` | Spacing from the previous row. 0 (a new run, no comparable predecessor) for the first retained row, after a gap of 0.5 s or more, and after a gap of more than two periods following a `t` or `-` row: a held finger or a scroller at rest moves nothing and writes no row, so that gap is a pause, not lost frames |
| `missed` | A **proxy**: `max(0, round(interval / period) − 1)`, with `period_us` = 1 / the screen's `maximumFramesPerSecond` at `start`. It counts callback spacing, not presentation: a display running below its maximum rate reads as missed frames, and an unchanged offset in a frame writes no row |
| `offset_cpt` | The scroller's committed offset along its scrolling axis (y unless it scrolls only sideways: on the Mac, its overflow says so when only one axis scrolls, whatever its content's height; otherwise, as on iOS, content wider than the scroller that fits its height), in hundredths of a point, clamped to JSON's safe integers (±(2^53 − 1)) |
| `phase` | `t` a finger dragging, `d` decelerating, `b` past its range, `-` neither. On the Mac, `t`/`d` come from the event the scroller's own wheel handler moved it with (`phase` or `momentumPhase` began or changed; an ended phase is `-`), a plain wheel is `-`, and a move outside a wheel event (a layout's) is `-` |

On macOS, phased trackpad replay (`tap … wheel … gesture`) is refused under platform
timing with `platform-trackpad-replay-unqualified`. AppKit has no validated completion
acknowledgement for this synthetic sequence, so an immediate layout read may see
zero or partial movement. Use a plain wheel event in an
agent drive, or reproduce the trackpad gesture in the normally running app. Frozen-clock
replay remains available for functional tests and does not establish live timing.

The iOS/tvOS 18 native-scroll prototype observes one mounted active scroller with a
passive `UIUpdateLink`: it leaves continuous-update, rate, latency and presentation
preferences at their defaults. It is disabled in release/production builds pending
device qualification. A hidden, zero-size host lifecycle view ends observation as soon
as the scroller leaves its window; the normal end/deceleration callbacks close it too.
This view has no hit target or accessibility element. Reads never create the observer.
A missing earlier update phase increments `nativeUpdateSamplesLost` and skips that
sample. The observer reports completion-deadline overruns. Its cadence is unknown:
passive updates can pause while a finger rests, so they contribute no FPS, interval
histogram or maximum-gap population. This observer is not presentation feedback.

On macOS, Develop offers Frame Health, and the card's Details and Share work as on iOS.
Actions follow the responder chain to the eligible window; an embedder opts in by
passing `frameHealthContainer` to `DevMenu.install`. The standalone adapter supplies its
host slot. The card takes the clicks within its bounds and moves without changing the
app's viewport. Details shows within the card on both platforms, with the app's frames.
Clear starts a new measurement on both platforms, discarding the figures, charts and
retained hitches for every source the card measures. It preserves the paused state and
the app's requested frame rate. On iOS this also clears the screen-update measurements.
Active reader updates are coalesced at half-second intervals across the process.
Lifecycle changes may publish immediately; there is no idle publication timer, and only
an iOS card measuring the screen reads on a timer of its own, twice a second while it
shows. macOS spatial motion, canvases and press feedback request the current display
maximum, including above 120 Hz; press clocks are per window and update when its screen
changes.

`exact.frame-health/2` is a versioned JSON schema. Field explanations stay here to
leave bytes for evidence. `coreSinceReload` counts every frame since the collector's
last reset, not only the retained rows: callbacks, frame intervals, missed and late
frames, and `frameTimeBoundsNs` and `workBoundsNs`, the bounds of the bins holding the
median, p99 and maximum frame time and work (`perf frames health`'s bins; a null upper
bound is the open last bin). A field is null where its source does not measure it, as
the screen's frame times, or where its bins do not hold every frame. `columns` names each field in a `hitches` row. Export keeps
the newest rows that fit, in chronological order, with `retention.omittedForBudget`;
it never reduces timing precision to fit. Sequences, captures and generations are
decimal strings; other numbers are safe JSON integers. `time.clamped` invalidates
precision claims for values beyond that range. `capturedAt` is wall-clock export
context only. All intervals use `CACurrentMediaTime`, in microseconds: a retained
hitch keeps one absolute timestamp and stores its other times as 32-bit microsecond
offsets (35 minutes either way) and durations (71 minutes).

| Row fields | Meaning |
|---|---|
| `sequence`, `capture`, `generation` | Event sequence since clear, capture ID, and reload/clock generation. Identity names the installed binary, not the source of every hot reload |
| `age_us` | Age at the export snapshot, measured from callback arrival, late apply end or late pending-work finish |
| `flags` | Evidence, workload and power bits below |
| `target_offset_us` | This callback/tick's platform prediction relative to the event; it is not intended content presentation |
| `period_us`, `requested_period_us` | Scheduled callback interval and this session's preferred host interval at the event; zero is unknown/default. Other owners may request a higher rate |
| `gap_us`, `callback_us` | Callback-arrival gap and synchronous callback duration. Gap requires a stable predecessor; zero means no comparable evidence. Apply and pending-work events have no callback duration |
| `before_gap_us`, `before_callback_us` | Previous callback's observed gap/duration in the same segment; zero without evidence |
| `after_offset_us`, `after_gap_us`, `after_callback_us` | First observed following callback's arrival offset, gap and duration; null if unavailable. At most two pending events receive this context |
| `owner_queued_offset_us`, `owner_began_offset_us`, `owner_finished_offset_us` | Matching asynchronous frame-update submission, owner start and owner completion, including decoding and host callbacks |
| `main_landed_offset_us`, `apply_began_offset_us`, `apply_finished_offset_us` | Main arrival and outermost presenter-apply boundaries. Apply excludes legacy sampler bookkeeping |
| `work_target_offset_us`, `operations` | Captured frame update's target and batch operation count; an apply without a frame target has no work target |
| `frame_start_offset_us` | Pending frame's start relative to its finish; null for callback and apply events. Its deadline is `target_offset_us` |

A pending frame that finishes after its deadline records a work event even when its
owner batch changes nothing and is skipped. Its origin is the frame's finish: the
latest of callback return, owner landing and any deferred canvas draw. The row has
no apply boundaries or workload/power flags. A late apply may also have an apply
event; these are separate observations, and the core late-frame count counts the
frame once. Synchronous work already has its callback event.

A report whose `source` is `ui-update`, the card's measure of the screen's UI updates on
iOS 18 and later, has no frame times and none of Exact's owner or apply boundaries, so
its rows have only `sequence`, `capture`, `generation`, `age_us`, `flags`,
`target_offset_us`, `callback_us`, `before_callback_us`, `after_offset_us`,
`after_callback_us`, `waited_us`, `exact_us`, `card_us` and `layouts`. There
`callback_us` is the update's work: the main thread's time from its scheduling until its
last Core Animation commit, less `waited_us`, the time it waited between them, as UIKit
lets it for input. The commit is as the card sees it, in an action just after Core
Animation's, behind any action ahead of its own in that phase, so a commit that ends
just before the deadline can count as late; an update with no commit seen ends at its
completion. The work is placed to end at the commit, so its effective start, the commit
less the work, is when it began only where its waits all came first. `target_offset_us`
is UIKit's completion deadline from that effective start, negative when the deadline
came before it; work longer than it is late. `before_callback_us` is the previous
update's work, and `after_offset_us` and `after_callback_us` the next update's effective
start and its work. `exact_us` is the part of the work in Exact's host phases (applying
batches, rows, text, scroll callbacks, pictures and waits on the runtime), `card_us` the
card's own, its drawing included, and `layouts` how many nodes' views UIKit laid out;
the rest is UIKit's, the system's and Core Animation's commit, and Exact's work outside
its phases, such as laying out those views. Null is unmeasured. Updates that follow each
other as one finishes are the main thread working without a pause; a single long one
between short ones is one stall, such as a new screen.

Offsets are relative to the event's origin; negative means before it. Null boundaries
are unavailable, never zero-cost work. Callback events attach the largest apply since
the preceding callback, otherwise the most recent apply only if it ended within two
scheduled periods. This is temporal evidence, not causal attribution. Queue delay,
owner elapsed time, main-thread landing delay and apply duration can be derived by
subtracting their matching boundaries. Elapsed time includes descheduling; it is not
CPU time. The report cannot attribute unobserved main-thread work, GPU execution,
presentation, input latency or native-only animations. Zero counts or an empty report do not establish healthy rendering. Live agent scheduler/apply parity remains unqualified; reproduce
outside an agent run for production behavior.

`flags` bits: 0 callback gap >1.5 stable periods, 1 synchronous callback past target, 2
captured tick apply past its target, 3 following callback known, 4 apply context known,
5 largest apply in the callback interval, 6 packed value clamped, 7 pending frame work
past its deadline; 16 motion, 17 spatial, 18 canvas, 19 frame tasks, 20
fill pending, 21 tick pending, 22 hatch frames, 23 workload flags known (otherwise bits
16–22 are unavailable); bits 32–33 thermal state (0 nominal, 1 fair, 2 serious, 3
critical), 34 Low Power Mode, 35 card shown, 36 card dragging. A `ui-update` row's bits
16–23 are the app session's and bits 35–36 the card's as its update was scheduled, and
bits 40–46 the users of Exact's frame clock, in any session of the process, asking for
frames then: 40 the session's clock, 41 a list's offset correction, 42 a navigation
reveal, 43 the scroll pump, 44 deferred heavy leaves, 45 a live SVG filter, 46 a
textarea's resize grip; with none of them, UIKit or the system asked. From iOS 18 the
scroll pump asks UIKit for updates through an update link of its own, which it does
only while no finger drags a scroller and none decelerates or animates a scroll, and
bit 43 is the app session's pump asking so. These cached
observations do not establish which activity caused the hitch.

Save received text as `report.frame-health.json` if needed, then use
`bun scripts/agent.mjs trace report.frame-health.json` for the expert readout. This
explicit recipient-side save does not create an app-side retention policy. Commit,
presentation and host-phase probes like those explored on `ide/trace-costs` can guide
a later targeted investigation; this bounded monitor does not run those probes.

Build diagnostics include stable ids and original file ranges. Locations are
1-based line/byte-column coordinates, with exclusive end columns; a usage, I/O or
manifest error has no range (line and columns 0). Honor related
locations when an error crosses a child prop, injected action, or imported file.
Do not use a character index as a byte offset in Unicode source.

```sh
bun exact.mjs contract build app.contract --json
bun exact.mjs contract symbols app.contract --name save
bun exact.mjs contract build app.contract -o /tmp/app.plan --map
```

The source map (`<plan>.map.json`, beside the plan) is separate from the plan and
keyed by its digest. Use it only for
the accepted generation it describes. The driver can connect layout to the
original declaration, component call sites, and winning style attribute.
Production artifacts do not need a development source map.

## The driver's operations

The driver has ten operations: `tree`, `screenshot`, `tap`, `type`, `state`,
`layout`, `logs`, `clock`, `prefer`, and `perf`. Variations are arguments, not new
commands; `prefer` takes CSS's media feature names (`"prefer prefers-color-scheme dark"`,
`"prefer prefers-reduced-motion reduce"`). On the web, a refused `prefer` of `media`, `page`, `fold`
or `mode` facts changes none of them; on the painted hosts (Linux, Windows and Android), a refused
`prefer` leaves every fact and substitute it sets as it was; on Apple hosts an earlier group can
stay applied. Outside that rule are `midi.*`, `permission.*`, `extension` and fault forms (sent
first as their own requests), app state that an earlier step changed (what an action did, and on the
painted hosts the state of a child the step removed, which comes back from its initial state), and
on the web a frame wait, read-back or tag read that fails after the page has answered, which leaves
the command applied. A `resize` or `intersect` handler that heard an applied step's layout hears its
return. On the painted hosts, an error that says not all was put back names what was not: a fact's
return that the app refused, or a GPU surface's error. The display's scale, which a hairline is one
device pixel of, is the device's: a simulator's or the Mac's own, and on the web and the
Linux host what `EXACT_SCALE=2` launches them at (1 otherwise; `"prefer display-scale 2"`
changes it under a native host, and `layout` shows the boxes that follow). Targets are `testId`s (or view ids): give every control a `testId` and
drive it on every host, iOS included (`agent ios`), never by screen coordinates.
On a machine with several booted iPhone simulators, name yours: `EXACT_SIM=<udid>`
for `agent ios` and the smokes, `--sim <udid>` for `host/apple/build.mjs`; a
choice among several is refused rather than guessed (another drive's simulator).
A target no `testId` carries resolves by a view's exact accessibility label or
text (`tap "Save draft"`); a name several views share refuses, naming them.
`type` also sets a control's value: `type "persona" "bob"` chooses a
`select`'s option by its `value`, and a date, time, range or checkbox takes
its value the same way, in a drive or a test (a tap does not open a native
`select`'s menu under the driver).
`tree --ax` prints the platform's accessibility properties without claiming
VoiceOver's reading order. An iOS simulator drive containing `tree --ax` enables
UIKit's accessibility runtime before launch and restores the simulator's setting
after launch. Library drives request this with `open({host: 'ios', ax: true})`.
On iOS a bar button item made for a button of a route header, a bottom toolbar or a
dialog header is joined to that button's node (the bar's own Back button is UIKit's);
`coverage.excluded` names `bar-items` when UIKit shows such an item's control and the
walk finds no element to join to its node.
`verify` on the web, iOS and Android reads `tree --ax` once at the first screen,
where each test ends and after the relaunch, and counts its findings as
`check`'s: a control with no name, an element exposed while hidden, one
reachable outside an open modal.
Use `tree` to find targets, `state` for data and delivery, `layout` for
geometry, `perf` for the work a drive cost (`perf <target> during "<op>" …`: per
plan site, evaluations, unchanged results, instances created and retired), and
screenshots for rendered output. `state.tasks` gives each task's next due time
(`null` while a gated task is idle or an `after` is spent) and `state.queued` each
queue mutation's waiting sends. Logs name refused operations and data errors.
Under the driver's clock no frame is presented, so `perf frames` measures a
live window instead: `perf frames live 3000` lets the page's clock follow the
wall for 3 s and reports the frames it presented (p50/p95/p99, late frames)
and each game world's frame, tick, feed and encode times, on the web's wasm
target (a game's). The world ticks on the wall in that window, so a hash
taken after it is not a seeked run's.
For a game canvas, JavaScript `s.tap("world", {mouse:true, at:[x,y]})` sends one
primary mouse click on web, macOS, Windows, and Linux (on macOS any node takes
it, so a click can land on a link inside a paragraph). `{contextmenu:true, at:[x,y]}`
sends a right-click on desktop hosts and the web. On Android and iOS,
`tap <target> contextmenu` delivers a recognized long press to the nearest node
with a `contextmenu` handler or `contextPopover`. Its handler runs and its menu
opens, where present; a handler needs no popover. Coordinates are relative to
the target's top-left; omit `at` for its center. Invalid, covered, or offscreen
points are refused. Mouse clicks also require held contacts to be released.
Windows' headless agent refuses a field's native editing menu before changing
its focus or selection; authored menus and handler cancellation still work.
The CLI forms are `tap world mouse [at <x> <y>]` and `tap world contextmenu
[at <x> <y>]`. `tap <target> hover [at <x> <y>]` moves the pointer with no
button down. On an `svg`, `tap <target> hover at <x> <y>` and, except under
iOS `--touch platform`, `tap <target> at <x> <y>` may name a point outside its
box to reach a shape that `overflow="visible"` draws past it.
`tap <target> auxclick` is the middle button and `clicks 3` a triple click (each
press counting 1, 2, 3); every click form and a wheel take `at <x> <y>` and
`modifiers Shift+Meta`, and `down … modifiers Shift` or `drag … modifiers Shift` holds
them to the lift. Chrome and macOS deliver these as a hand's (on macOS through the
application, so its local event monitors see them). Other carriers answer
`delivery: "unsupported"` for forms they cannot carry; Firefox and WebKit carry
clicks and wheels at a point, including wheels with modifiers. A word a form does
not use is refused by name. `tap stage wheel 0 -20 modifiers Control`
is a pinch's wheel; `tap world drop a.board` drags a file in (web, macOS, Windows, Android). Plain canvas taps and held contacts are
fingers, so their platform pointer identity and retained press history can differ
from a mouse's; use the intended physical input when comparing game saves.

On Firefox and WebKit, a wheel positions the pointer at its delivery point first;
if it moves, the reply's `hovered: [x, y]` reports that input. To compare wheels across engines,
use `session.tap(target, { hover: true, wheel: [dx, dy] })` on every page. It resolves
one viewport point for the hover and wheel, keeping it if hover changes the layout.
The wheel may also name `at: [x, y]` and `modifiers: 'Control'`.
`conform.mjs --browser` does this and reports the comparison as hover followed by wheel.

`tap` and `type` scroll a target whose middle is out of view into it first (its
nearest scroll containers, then the page) and say so in the reply's `scrolled`.
A tap aims at the target's middle, or, where the target is not there (a wrapped
inline run, whose middle can fall between its lines), at the middle of the first
of its lines that is; a tap whose point lands on something else fails, an
ancestor that would take the press itself included.
A tap that names a node presses that node, never a control inside it: a node
with its own `press` (or a link) whose middle holds another — a post row's link
card, its Like — is pressed at the nearest point of its box the search finds
that reaches it (the reply's `avoided` names what the middle holds), or refused
when it finds none; a node without one is refused when its middle holds a control
(`tap post-0 would press card-0 inside it; tap card-0, or tap post-0 at <x> <y>`).
The search tries a grid of about 12 points, then about 3 points and the box's
edges 1 point in, so a reachable strip thinner than that, away from the edges,
can be missed: then name a point. `tap <target> at <x> <y>` presses at a point
from the target's top left, whatever a finger there reaches, on every host. What
a press there would deliver counts as a control: a node with its own press, an
SVG element, an inline run or link, a form control or text field (it toggles,
opens or takes the focus), a grouped list's row, a surface's action button and a
canvas that takes input. A disabled node presses nothing (on the web only a
disabled form control: `disabled` on a box means nothing there). On iOS without
`--touch platform` a refused tap has still dismissed, or begun to open, a
painted popover, as the tap's first step.

On iOS a `transformDragFor` handle that is not a button, a text field or a
textarea and has no `press`, `dblclick`, `contextmenu`, `pointermove`,
`pointerup` or `pointercancel` handler takes a touch only once it moves: a tap
in it reaches what is under it, and the handle still hears that touch's
`pointerdown`. A tap that names such a handle lands there: its reply's
`pressed` names what it pressed under the handle (`null` when nothing there
takes a press), and with `--touch platform` its `landed` names the node the
touch landed on.

`type` on a control sets it as a person choosing would, with `input` then
`change`: a `select` takes an option's value or its label, a date, time or
`datetime-local` input its HTML value (`2026-10-09`, `14:00`,
`2026-10-09T14:30`), a range a number, a checkbox `true` or `false`, a radio
`true` (it is unchecked only by checking another of its group). A
`select`, a range and a date, time or `datetime-local` input follow a text
field's rule (LLP 1069.001 D4, amended): the control's own `input` or `change`
action that assigns a slot its `value` reads shows the committed value, even
when it assigns the value the slot had, so an action can cap a range or refuse
a choice. Its `change` carries the value its `input` action left showing. The
web's colour well, `input type="color"`, follows the rule too. An action that
writes nothing, or only sends a mutation whose reply will write the value,
shows the choice until the bound value changes. This holds on every host, and
`type` replies with what the control shows. A checkbox still snaps back to its
bound `checked`.
`type` puts no text in a field that is `disabled`, inert or `readonly`, and every host's
driver says why; the web replies `view <id> is disabled or inert` or `view <id> is readonly`.
On a text field or textarea `type` inserts the text, one `input` (in a CLI op the
text is the rest of the op's words, joined by one space, quotes included:
`"type new-task buy milk"`;
in a test file each value is one quoted string, a checkbox's `"true"` too); `change` comes as a
person's would, when the field commits (`type <id> key Enter` on a field, or the
focus leaving it), so an edit saved on `change` needs one of those (on macOS a
`tap` on a button leaves the focus in the field, and commits the field's `change`
before the button's `press` runs). A CLI drive's
input does not wait for a request its action sends; `clock data` lands it.
A drag starts at a point with `from`, as in `tap stage drag 300 0 from 50 400`.
`tap stage at 50 400 drag 300 0` is refused. A held contact is `tap stage down at 50 400`,
then `tap hold <ms>`, `tap move [by] <x> <y> [over <ms>]` and `tap up`.
`tap <target> drag <dx> <dy> … during "<op>" …` runs the quoted reads after the
move, with the finger still down, before the hold. Under `--touch platform` the
lift is scripted, so the reads run inside the hold and `during` needs one
(`hold 300 during "state"`). Under the agent's clock the gesture moves the clock by its
`press`, `over` and `hold` as the finger makes them (under `--touch platform` on real
time, as a `clock +<ms> real` would), so the app's `every` and `after` run while it is
held and `performanceNow()` in its pointer actions reads how long it was pressed. `tap <target> drag to <other> [at <x> <y>]`
ends the drag on another node (refused by name when it is not mounted or off
screen); a drag that should autoscroll a list or a board is `drag dx dy hold ms`. On iOS
without `--touch platform` a drag scrolls the scroll or list it starts on with the
finger, no fling; any other drag there is refused, naming the flag.
On the Android APK reader, a named scroll or list receives deterministic scroll
samples; the reply labels native touch recognition and fling as unobserved.
Presenter-owned pans keep their contact path. Scroll samples cannot hold a touch
for `press`, `hold` or `during`; use native device input to verify those gestures.

`into keyboard` (library: `drag.into: 'keyboard'`) lets the end pass the
viewport's bottom, down to the screen minus its bottom safe area. It requires
an iOS simulator with `--touch platform` and the software keyboard up at the
press. The start stays in the viewport. For a held dismissal on a transcript
whose `keyboardDismissMode` is `"interactive"`, write `tap transcript drag 0 200
hold 1000 into keyboard during "state"` and compare `keyboard.top` with the
finger's endpoint.

Append `then dx dy [over ms] [hold ms] [during "op" …]` to script another leg
with the same finger, in a drive or a test file. For example:
`tap handle drag 0 120 over 300 hold 500 during "layout" then 0 -120 over 300 hold 500 during "state"`.
Each delta starts at the previous endpoint. Under `--touch platform` all legs play
in one XCTest synthesizer record, with one down and one up, and reads run inside
their leg's hold; if they outlast it, the drive fails. Elsewhere the carrier's
contact plays them; on iOS without `--touch platform` only a test's drag can. The complete path must stay inside the
viewport (or the extended end bounds with `into keyboard`), last at most
10 seconds, and spend at most 2 seconds moving, across at most eight legs.
Library calls use `drag.path: [{dx, dy, over, hold, during}]`
for the additional legs, with `during` read functions. Separate requests never
keep an iOS contact down.
Under `--touch platform` a tap replies `viewGone: true` when its view left the
window before the finger lifted, so that view had no lift (UIKit rebuilds a
grouped row's detail button in the first seconds after the list appears), and
`downAfterLift: true` when the window had the down only after the finger lifted
(the app busy, or the system slow to deliver it; a UIKit switch in a list cell
takes a down and a lift that arrive together as no tap). Read the state, and tap
again if nothing changed; `touch.dispatched` less `touch.ended` says how late
the down was, and an app that blocks its main thread that long loses a
person's tap too.

### Drags on iOS

A wheel (`tap <scroller> wheel 0 300`) and, without `--touch platform`, a drag on
the scroll or list it starts on (`tap <scroller> drag 0 -300`, past the screen
too) leave it as a person's scroll by that distance does, with no glide: the
content moves that far, a large title collapses as it goes, and a scroll back to
the top opens it again. A drag moves over `over` milliseconds (250 by default),
including one that ends past the screen; live frame capture observes the motion.
As a person's, none stops with the content partway under
a large title: it eases to the title's open or closed rest, whichever is nearer,
so under one a wheel of 20 from the top moves nothing (with a search field in the
bar it stays where it ends: not measured). Under `--touch platform` a drag whose ends
are both in the viewport is a real one (`delivery: platform`): the content follows the
finger once UIKit's pan begins, some 10 points in. Without a hold it glides on
after the lift, and `clock settle` waits up to 4 s for it to stop (`reason:
"scroll"` past that). Held for `hold 100` or longer it stops with the finger,
which the runner steps a point across the drag and back in the hold's last
150 ms, as a finger does (measured along a list); `hold 50` still glides. With
`into keyboard` and the keyboard up at the press, an end below the viewport
stays `delivery: platform`, down to the screen minus its bottom safe area;
farther ends are refused. Without that option, a drag that ends past the
viewport is the agent's drag above, `delivery: recognized`.

On macOS a wheel is applied at once, with no momentum and no rubber band.
`tap <scroller> wheel 0 600 fling` is a trackpad's fling instead: the driver
posts its events to the app through the window server, AppKit glides and bands
as it does for a person, and the reply comes when the scroller rests, with its
`offset` (on the real clock; the session's clock does not move). `wheel 0 3000
hold` leaves the finger down, so `layout` and `screenshot` see a band pulled
past the end, and `wheel 0 0 release` lifts it; a drive that ends with a hold
open lifts it too. These need the terminal's Accessibility grant (System
Settings › Privacy & Security) and a window that is on screen; without either
the operation fails and says why. A pull that starts at a scroller's end goes to
the scroller around it that scrolls on that axis (`overscroll-behavior: auto`);
with none around, or under `contain`, the scroller bands where it is, and under
`none` nothing moves.

`tap <scroller> wheel 0 600 paced` plays a fling inside the app instead, one
continuous wheel event per frame at the screen's rate: the finger's travel over
100 ms, then its momentum, slowing by 0.95 a frame. It needs no grant and no
window on screen, and the reply comes at once with the gesture's `events` and
`ms`, so wait it out in real time (`perf frames live <ms>`) under `--timing
platform`. `wheel 0 0 paced plan 0,300,1300;0,-250,700;…` plays several flings
from one request, each `<dx>,<dy>,<ms>` with the time until the next touches
down, which stops whatever still coasts, as a finger on the pad does. One
request keeps the drive off the main thread while the flings play, where a
`tap` per step resolves its target each time. The events carry no gesture
phases: AppKit applies only the first event of a phased gesture that did not
come through the window server, so its own momentum, rubber band and scrolling
thread do not run. What a paced fling measures is the app's work per frame of
a scroll, not AppKit's scroll physics.
During a reorder `state.reorder` reads `{ item, from, to, before, phase,
ending }`; a grouped grip also takes `type <grip> key Space` and the arrows. `clock +N` moves the virtual clock without
waiting for a store's or the network's reply on real time (unless a timer fires
first); its reply says what is still in flight (`inflight`, on every host), and `clock settle` lands it.
On the web JS target, a single jump can deliver several timer-driven DOM edits together
to a `MutationObserver`. To observe an intermediate value, advance to that time in a separate clock step.
A request the server holds, marked `exactHeld: true` (a long poll, LLP 1016.000 D9), is the exception: no
clock waits on it, neither a jump nor `clock settle` nor `clock data`, and each of their replies names it
(`held`, `heldTargets`; `state.pending` marks it `held: true`). Its answer must be safe to supersede.
After an action that causes a push you will read (a write the server echoes, a build's report), say so with
`clock held [<target>…] [<n>s]`: real time passes with the clock frozen, so no timer fires, until each held
request in flight (or each named) has had one reply, the server's own timeout answer included; then `clock
data` lands what that reply started. Past its bound (20 s) it answers `settled: false, reason: "held"`,
naming the targets that had none.
A stream counts as landed when its first mapped value commits, so for state it
reaches later (a socket's READY after HELLO), wait with
`clock until state <path> == <literal> within <ms>` (or `state.<record>` for a
record of the `state` reply): real time with the clock frozen, polling `state`
until it equals the literal; a miss fails naming the last value. The literal is
JSON, compared whole: a string in double quotes, a number, true, false, null or
a list of those (`== "READY"`, `== []`, `== ["a", 1]`); the parser refuses
anything else.
`clock settle` can advance virtual time for running finite, unpaused transitions
and animations, firing timers due on the way. It can also advance to a task
due within 1 ms, including one armed at mount (`after(1, …)`).
`clock data` takes clock ownership, including after `--timing platform`: it freezes
platform timing at the current instant and leaves the clock held after the reply.
It lands data without moving that clock: the data module's activation and
every request in flight, each answer's `then` with it, and answer timers already due.
Future answer timers and app `after` and `every` timers stay pending. The reply
names an answer waiting on its timer and a task due a commit later.
`clock settle` can move the clock to run them. A CLI drive's
first operation runs at boot and may come before that has landed (an authored test
lands it before its first step), so a drive that reads or taps data starts with `clock data`
(a `tree`, `layout` or `screenshot` taken before the clock first moves, with a request
in flight, says so on stderr).
A playing `video` or `audio` is on real time too: the clock never seeks or holds it, so
between operations it moves only as far as the drive took. `clock +N real` lets
N ms of real time pass with the clock moving beside it, a step at a time: a
video plays that far (its `timeupdate`s arrive), and a reply that lands in the
span lands (LLP 1042 §3). On Apple's hosts `state media` reads each video's
player: its `renderer`, `paused`, `currentTime`, `muted` and `volume`. Under the
agent a video never takes the audio session, so the app's `audio_session` is not
applied and a drive cannot show that it is heard (AVKit's speaker shows a slash).
On iOS, AVKit's own controls (`controls=true`) show only for a real touch: tap the
video under `--touch platform`.
`clock +N real until <path>` is a test harness's affordance, not something an app
drive needs: the same real time with the clock beside it, ended early once the
file at `<path>` (a local path, not a URL or a glob; its directory must exist)
exists, which the harness driving the drive writes at the event it waits for. The
clock moves by exactly the real time gone, and the reply says `until: "met"` (at
once, `real: 0`, when the file is there already) or `until: "bound"` after N ms.
Under the driver a picker, an export, a share or an auth session opens no panel:
it is held and `state` lists it under `pending` with its capability. Answer it by
the node its answer arrives at (the `id` the command names) or by its capability:
`type @folder-input path/to/folder`, `type @pick photo.jpg`, `tap @open-directory
cancel`. `@N`, its ticket, works too, but a ticket counts every request before it,
so it differs between hosts and runs. On Linux, Windows and Android a tap on a date
or time control holds its picker the same way, by the control's kind: `type @date
2026-10-23`, `type @time 09:30`, `tap @date clear`, `tap @date cancel`.

Under the driver, `requestPreciseLocation` from `@exact/geolocation`, called while the
status is approximate, waits on a `precision` ticket when the app grants
`device.geolocation`: `tap @precision allow`, `deny` or `cancel`. With only
`device.geolocation-approximate` it offers no ticket and answers the approximate status.
The web has no precise request: there it fails with `NotSupportedError`.

Authored tests are a smaller language over that API:

```contract-test
test "an action uses its computed next value"
  expect state count == 0
  tap "advance"
  expect text "result" == "1/2"
  expect state doubled == 2
```

This test goes with the complete example above. A test opens with its launch
lines — `size 1200x800`, `epoch "2026-09-21T12:00:00Z"`, `time-zone
"America/New_York"`, `locale "fr-FR"`, `seed 7`, the driver's flags of those
names, and `fresh` (the Snapback dev server emptied first, `fresh
"seed.json"` seeded from a file; [Snapback tests](recipes/snapback-tests.md)) —
written first in the test or, for every test, at the top of the file.
`secret "<name>" "<value>"`, a launch line, seeds a plain `secret.keep <name>` value in
the test's store. The app must grant that name, and a presence-locked name is refused.

`prefer prefers-color-scheme dark` sets a media preference before the first
observation. It can lead the test or the file, or appear later to change the
preference between steps. Use the driver's CSS media feature names and values
(`prefers-color-scheme light|dark`, `prefers-reduced-motion reduce|no-preference`,
and the other media preferences listed above). `prefer permission.notifications
granted` sets a module's permission the same way, as the driver's `prefer
permission.<name> granted|denied|prompt` does. A test's leading value overrides
its file's default for that name only. Duplicate names at file level or among a
test's leading launch lines are errors; later steps may change the same name.
A bad name, value or unsupported emulation fails that test at its line.
`reload` and verify's relaunch keep the latest applied preferences. On native
hosts they are applied after connection, before the test observes the app;
they do not set its appearance before mount. MIDI's `prefer midi.…` remains a
step inside a test.

`prefer root-font-size "24"` sets the root text size in pixels for a large-text
fixture. Other single-value page facts, such as `prefer online false`, follow
the same launch, override and reload rules and use the drive's parser and name
aliases. Hosts refuse facts they cannot substitute. The hinge's facts (`posture`,
`segments`, `gap`) and mode pins require a drive.

`prefer extension store.outcome="cancel"` sets a package substitute.
A leading line supplies it before boot. A later step changes subsequent calls,
and `prefer extension store.outcome=clear` restores the package default.
A package that reads its substitute only at startup sees a mid-test change
at the next launch. Reload and verify's relaunch receive the current values.
Each test and each replay starts again with the package defaults.

Before the first step (and after a `reload`) the driver waits for the app's data
as `clock data` does: its data module activated and every request launch started
(a store's open, a fetch) answered, including answer timers due at the current
clock. `before data`, a launch line, skips the
wait; what has landed then is the host's (a native app runs on real time before
the driver connects).

To test an error path, use `fail fetch "<url prefix>"`. Every later fetch that
matches the URL prefix fails as a refused connection does
on that host (a TypeScript source's `fetch` rejects with `FetchError` kind
`"Network"`; a Rust source's request settles `Failed { kind: Network }`), and it
never goes out. Leading the test it is armed before the first data load, so
"the API is down when the screen opens" is the launch; later it is a step.
To test going offline after the data loaded (a Snapback4 partition, which
cannot open before its first sync, is the usual case), put `clock data` first;
a runner note names a `fail fetch` armed before the data loaded (once per file
for a file-level line, and skipped when a more specific `answer fetch` covers
that prefix).
`times N` fails only the next N; `pass fetch "<prefix>"` stops it; a counted
fault that never fired fails the test. A fault reaches only fetches that start
after it: a request already in flight with the same arguments is reused by the
runner (one request per resource and arguments), so re-opening the screen while
it is pending gets that request's answer, not the fault. Arm the fault before
the request starts (as the launch line, or before the step that first loads
it), or let the pending one settle (`clock data`) first. The app's own `catch`, error record and
retry run, so this checks the real error handling (LLP 1103). A drive takes
`--fail-fetch <prefix>` at open and the ops `"fail fetch <prefix> [times N]"`
and `"pass fetch <prefix>"`; `state.faults` shows each prefix's hits.
URL prefixes match literally or by normalized origin and a case-sensitive path,
query and fragment. On native hosts, a path such as `"/api/"` resolves against
the selected backend or the build's concrete `net.fetch` grants, including those
from its Rust data crate. Use a full URL when the concrete grants leave the
backend ambiguous.
On the web, with a `net.fetch self` grant, the ops and a test's steps can write the
prefix as `self`, `self/<path>` or `/<path>` for the page's own origin; `--fail-fetch`
takes only `/<path>`. `/<path>` is refused as ambiguous when the app also grants an
`http` or `https` origin: write `self/<path>` then. Native hosts have no page origin
and refuse `self` prefixes.
With only a `net.fetch loopback` grant, a prefix written as a literal loopback URL
(`http://127.0.0.1:8080/api`) matches. `backend` and `/<path>` are refused,
because that grant names no port: write the literal URL.

Each HTTP attempt of a long poll can take a matching fault, including an
attempt with its updated cursor. It retries as after a network failure;
`state.streams` shows the backoff in `retrying`. A successful reply resets
the backoff. Other stream types do not take fetch faults.

```contract-test
test "the list shows an error, then retries and loads"
  fail fetch "https://api.example.com/recipes"
  expect text "error" == "Couldn't load recipes."
  pass fetch "https://api.example.com/recipes"
  tap "retry"
  clock data
  expect tree has "recipes"
```

`answer fetch "https://api.example.com/greeting" with 200 {"text":"Hello"}`
supplies a response without contacting that service. Leading a test or the file,
it is installed before the first resource load; later it is a step. The real
source reads its status, headers and body. A quoted string supplies plain text;
JSON supplies `application/json`. Optional `header "name" "value"` pairs before
the body set response headers. Use a text body to test malformed JSON.
An answer replaces a failure or answer at the same prefix; `fail fetch` replaces
it with a connection failure, and `pass fetch` clears it. The longest live prefix
decides. Reload carries the current table, and tests start with independent tables.
On the web, the carrier gives the table only to the top-level document on the
original app origin, excluding child frames and pages on other origins.
Development render servers apply the fixtures while rendering request and cached
pages, preserving unrelated server-fetched answers in the checkpoint. Fixture
renders are not shared or cached between requests. On adoption, only answers that
fetched a URL matching a table prefix are asked again, including a prefix cleared
by `pass fetch`. Other rendered answers stay settled. A delivered response does
not excuse a resource failure from `expect no failures`. An injected connection
failure remains arranged after
its prefix is replaced or carried through reload.
Fixtures keep request validation, file-read grants and upload limits, deadlines,
response limits and native HTTP caching. Native prefetch and its foreground
fallback use the same fixture. A web response and its clones keep the request URL
and read-only headers.
Unmatched URLs still go to the network. `answer fetch` covers buffered HTTP
responses (including `exactBodyTo`, writing 2xx bodies to the destination file
and leaving it untouched on non-2xx); redirects are not supported. To inspect
loading UI or test `exactTimeout` / `AbortSignal.timeout` deterministically
without a live server, use `hold fetch "<prefix>" [method <M>]` to park matching
admitted requests across `clock data` and `clock settle`, then advance virtual
time with `clock +<ms>` or dispatch parked requests against the current fault
table with `release fetch "<prefix>" [method <M>]` (LLP 1158.000). To see a
screen where one source has not answered and others have, `hold source <name>`
keeps the results of the resources that read it, leaving them pending and showing
what they showed (a fresh ask, what it shows before any answer) until `release source
<name>` publishes them in the order they became ready (LLP 1103 D5a; native hosts
only). For HTTP(S)
`exactStream` event and byte streams, use `answer stream "<prefix>" [method POST]
with 200` followed by indented `event`, `bytes`, `end` or `fail` lines with
cumulative `after <ms>` delays, and `pass stream "<prefix>"` to disarm it.
`after 0` events land on `clock data`; later events park across `clock settle`
and advance on `clock +<ms>`, letting a test interact mid-stream without a live
server. See the [authored-test grammar](contract-grammar.md#authored-tests) for
limits.

To write through the app's own server as another person, `request POST "/items"
{"title": "Bread"} as grace` is the driver calling it (`Authorization: Bearer grace`,
under app.ts's local URL; a status outside 2xx fails the step with the status and
body, unless `… as bob expect 409` says it is the refusal the test wants). Each
persona also keeps a per-test cookie jar across responses and redirects (surviving
`reload`, scoped to the setting origin with port, keeping `Secure` over loopback HTTP,
ignoring `HttpOnly` and `SameSite`, and expiring on wall-clock time; a `request`
without `as` keeps and sends nothing). The app shows the write when it next reads: `clock +<its poll's ms>`, `clock
data`, then `expect` ([your own REST server](recipes/rest-backend.md),
[authored tests](contract-grammar.md#authored-tests)).

An `agent` drive uses a server already answering at the app's URL; `test`, `verify`
and `agent --test` start their own. When no live drive started that server, the drive
says so in one line. The line names the pid and command that hold the port, and says
the drive uses that server and its data. Stop that server to have the drive start the
server's entry itself.

A slow server is bounded in the source, not the view: `fetch(url, {
exactTimeout: 10000 })` cancels the exchange after 10 s (headers and body) and
rejects with a `FetchError` of kind `"Timeout"`, which the source catches and
answers as any failure (a Rust source's request takes `Request::timeout(ms)`;
a request the runner lets go before its deadline gets no outcome, so no
`Timeout` reaches `parse`, and `forgotten` tells the source it ended).
Without it a stalled fetch waits the platform's limit (60 s without data on
Apple). Test the error state with `fail fetch`, as above; a timeout itself is
tested against a stand-in server that never answers (the reference's
"exactTimeout"). A stream that may go silent (a WebSocket, an event stream,
a byte stream) takes `exactIdleTimeout: ms` beside `exactStream`: the host
ends it, as one
`error` event of kind `"Timeout"`, when nothing has arrived for that long,
and the app refreshes the resource to open it again (the reference's
"exactIdleTimeout"); `fail fetch` does not produce it. For small teardown
requests on the web (analytics or flush beacons sent as a tab hides or closes),
pass `keepalive: true` on `fetch` in TypeScript or call `Request::keepalive()`
in Rust: the web host forwards Fetch's `keepalive: true` for plain HTTP requests
with bodies up to 64 KiB (combinable with `exactTimeout` / `Request::timeout`),
with no guarantee that `parse` runs after page teardown. Bodies over 64 KiB,
streams, `exactBodyFrom`, `exactBodyTo`, `ReadableStream` bodies and non-HTTP
work are refused on every host. On native hosts `keepalive` is a validated
no-op: in-flight effectful requests are guarded by `must_finish`, and background
uploads or downloads use `@exact/background-transfer`.

A test whose text depends on the date names its `epoch`; without one it runs at
the driver's 2026-01-01 UTC. A drive or test whose app talks to a live backend
(`snapback4 dev` runs on real time) says `--epoch now` or `epoch now`: the
machine's clock, read once at launch, from which `clock` moves the date as
before, so the app's dates agree with the server's but differ run to run.
A test can finish `tap "id" [dblclick|contextmenu]` with `at <x> <y>`, as in
`tap "paragraph" contextmenu at 40 30`. The offsets are CSS pixels from the
target's top-left corner. Use numbers such as `0.05`. The parser accepts a
leading minus, and the agent reports its own refusal if the point is outside
the box or covered. Other steps include `tap "id" hover`,
`tap "id" modifiers "Shift+Meta"` (a press with keys held),
`tap "list" into "key"` (a virtualized list's row brought into view by its key,
so the next step can tap a row outside the rendered window),
`tap "id" pinch <scale> [at x y]` (two fingers about the target's middle or `at`, `scale` greater than 0: a
zoomable `scroll` zooms, a `transformDragFor` handle scales its photo, and on iOS and iPadOS the innermost `pinch` or
`pinchrelease` binding that holds both fingers, 40 points to either side, hears it),
`tap "id" swipe <left|right|up|down> [at x y]` (the platform's swipe as a real flick, a fast
drag of 120 points from the target's middle or `at`; iOS, where a test file takes real
touches for it),
`tap "id" drag dx dy [from x y] [mouse] [press ms] [over ms] [hold ms] [into keyboard] [during "op" …]`
(a finger, `pointerType` touch, where the carrier has one, unless `mouse` names the left button; `during`
is last: quoted reads, `clock`, or — on a leg that moves or an explicit zero-travel leg with `hold > 0` — `expect state`, `expect tree`, `expect text` or `expect layout` (excluding `baseline`) checked once in order against each waypoint's recorded reply after the drag lifts, with `expect layout` preflighting unlisted, ambiguous, unshown or boxless operands before pointer down; `press` and `hold` advance the virtual clock, except under
`--timing platform`, and `over` does not, so on the virtual clock a GPU surface's
samples of one move share its time, `at_ms`: give them times with `--timing platform`,
or with a contact's phases, each hold before the step it times, as `tap sky down`,
`tap hold 16`, `tap move by 0 -20`, `tap hold 16`, `tap move by 0 -20`, `tap hold 16`,
`tap up` (the last hold lifts the finger a frame after its last move); on an iOS simulator it is a real UIKit gesture, so a swipe row's
full swipe performs its action),
`tap "id" drag to "other" [at x y] […]` (it ends on the other node's middle, or
at a point in its box; a card dropped on another list; on iOS a `tap` naming a
native swipe action's control performs it as assistive technology does, with no
swipe, where the web's tap scrolls the row to it, and `--touch platform`, as in
`bun exact.mjs test ios --touch platform`, makes every tap a real touch),
`type "id" "text"` (sets the value), `type "id" "text" append` (after the value
the tree shows, as typing after a prefill), or `type "id" key "Name"`
(`down`, `up` — its `keyup` handlers hear it — or `for <ms>` on the virtual
clock, repeating as a held key does: a keydown with `repeat` true 500 ms after
the down, then every 83 ms),
`type "id" paste "text"` (⌘V on macOS, Ctrl+V elsewhere, then the paste; a `key` handler that `preventDefault()`s that chord keeps it from landing), `type "id" copy`, `type "id" cut`, `pick "id" "path"…` or
`pick "id" cancel` (a held picker or export, by its node or capability as
above; paths are the test file's), `clock settle|data|+ms|+ms real|ms` (`data`:
what is in flight lands, with each answer's `then`, the clock unmoved), `clock held [<resource>…] [<n>s|<n>ms]`
(the driver's: real time with the clock frozen until each held request, or each named, has had a reply, such as a
long poll's after a push the test caused, within the bound, 20 s unless given;
then `clock data`), `clock until state <path> == <literal> within <ms>` (or
`state.<record>` for a record of the `state` reply; real time with the clock
frozen until it equals a string, number, `true`, `false`, `null` or a list of
them), `resize 800x600` (the window, mid-test), `reload`
(the app restarts on the store it had, including a `secret.keep`, its state and
clock starting over, so a test shows what persists; the web reloads its current
URL, including its agent launch facts; on Linux, Windows, macOS and iOS a
native app reopens at the drive's path or app scheme `--url`, otherwise at
its no-link cold launch location:
where the routes' `launch=` names, else the manifest's `start_url` on Apple,
`/` on Linux and Windows; an HTTP(S)
`--url` selects a development server, not a launch location. Native reload
builds a fresh navigation stack; `at` changes only the first launch, so
assert a detail-route launch before reloading. Android's APK reader opens
these launch URLs and a leading `at` path as its launching intent's data, as a
link opens the app; `agent android --headless` runs
the Linux host on Android and accepts both. See
[reload and native launch tests](contract-grammar.md#authored-tests)),
`close` (the window's close button, as ⌘W: a `beforeunload` that
calls `preventDefault()` keeps it open and the test goes on to the app's "Save
changes?"; macOS and the web), `back` (the platform's Back: a dialog's cancel,
a sheet's dismissal, the pushed route popped, or on Android a return from another
declared tab's root to the first declared tab; a refusal is a note, nothing to
go back from fails),
`screenshot "file"`, `expect tree has|missing "id"`, `expect disabled|enabled "id"` (a control's
`disabled`; a `tap` on a disabled one fails its step on every host), `expect open|closed "id"`
(whether a mounted `popover` or `dialog` is currently open), `expect focused "id"` (the
node holding the keyboard focus), `expect layout "status-mark" height <= 24`
(reads the presented box in viewport points), `expect layout "row" top >= layout "row-at" top + 2`
(checks a minimum gap between boxes), `expect text "id" == "…"`
(the node's text; a control's value, so a `select` reads its chosen value, not its
options, and a checkbox with a `checked` binding `true` or `false`; else its descendants' — a button's label — else a field's value),
`expect name "id" == "…"` (the host's accessible name from `tree --ax`), and
`expect state name == <literal>`, where `name` may go on into a record's fields
(`board.active.present`), a list index (`rows.0`) or a list's `length`
(`rows.length`). A literal is a number (negative allowed), string, bool, `none`,
`some(literal)`, list (`["a", "b"]`, `[[1, -2], []]`), or shape with literal fields
(`Point(x=1, y=-2)`). `==` and `!=` compare the whole value
structurally (`expect state shown != "hint"`). Numeric bounds use `>=` or `<=`
(`expect state offset >= 90` and `expect state offset <= 110`); they require a number, without coercing strings or bools.
`expect state mode in "idle" "ready"` checks literal membership; alternatives use the same
literals as `==`, separated by spaces. Every operator also accepts a state path on the
right: `expect state pinned == state locked`, `expect state offset >= state minimum`,
or `expect state mode in state allowedModes`. Both paths read the same state reply.
Bounds require two numbers; `in` requires a list whose element type matches the left.
Incompatible path types fail compilation with both types named. A missing path on
either side fails, including with `!=`; a present `none` compares as a value. A
mismatch prints both values and the right-hand path when present.
`expect wakelock held|released` reads `state.wakelock.held`: the runner's record of displayed elements requesting the
lock, not whether the OS or browser granted it. A mismatch names the holding
view ids and their testIds when present, or says nothing holds it.
A failed expect names any resource that
failed, and why; with no input before it, the requests still in flight (the boot's
own, or what a `clock +N` left on real time). An input step ends with what it settled: an answer the data
module gave in the input's turn, and its mutation's `then`, are there for the
next step. Storage work that has answered by the end of a web input may still
be pending on iOS, macOS or Linux. Use `clock data` to land pending replies and
run their `then` actions at the current virtual time. Use `clock settle` before
an `expect` that depends on motion having settled. It can also advance to a task
due within 1 ms, even if the task was armed at mount and no motion is running.
Use `clock +N` to advance to a timer's due time directly.
`type "id" key "Name"`
focuses the target if it takes the focus (else leaves the focus where it is)
and presses the key as a keyboard would on every host: its `key` handlers,
then its default — `"7"` types into a field, `"Enter"` submits it (a
textarea's breaks the line), `"Space"` presses a button, `"r"` reaches an
`aria-keyshortcuts="r"` button — then releases it through the `keyup`
handlers at the focus. A chord holds its modifiers for the key, in
Playwright's spelling: `"Shift+Enter"`, `"Meta+s"`, `"Control+Alt+ArrowLeft"`
([keys](contract-grammar.md#keys)). `"Mod+K"` presses the same chord as
`aria-keyshortcuts="Mod+K"`: Command on Apple platforms and in a browser running
on one, Control elsewhere. Use `Mod` only as a modifier, once, and not with
`Meta` or `Control`. As a keyboard does, on every host, each modifier is its own
key first: a `key` handler hears `Shift`, then `Enter` (with its `shiftKey`), so
a handler that treats any key as typing must skip `Shift`, `Control`, `Alt` and
`Meta`. A paste is the same (`Control` or `Meta`, then `v`), and so is a click
or a wheel with `tap … modifiers` on Chrome, Firefox, WebKit and Linux, and a
right or double click with modifiers on Chrome. Each modifier comes up after the
key, in reverse, without its own bit, so a `keyup` handler hears it too. Still
flags only, with no modifier key of their own: Apple's taps, a drag's phased
`tap … down`/`move`/`up` (Chrome and Apple; other carriers refuse modifiers
there), and a key a canvas world takes on Apple. Not every interactive driver
operation is a test-file statement. `contract test` parses and prints JSON;
`agent.mjs <host> --test <file>` actually drives the app.

Test the behavior being changed: a filter retaining row identity, a text edit
sending the new value, an async error retaining its placeholder, a route back
restoring a screen, or an animation at a specific virtual time. An assertion
that restates a constant is weaker evidence than the user's actual sequence.

## Repair common mistakes

| Refused or misleading form | Accepted direction |
| --- | --- |
| `action save writes item` | Delete the clause; effects come from the body |
| `transform` on a box with 3D functions, percentages in `translate`, SVG grammar, > 32 functions, or a bound string (`lower-attr-tag`) | A box's `transform` takes CSS's 2D function list (`matrix`, `translate`, `translateX/Y`, `scale`, `scaleX/Y`, `rotate`, `skew`, `skewX/Y`, or `none`, at most 32 functions) as a literal or literal choice, composed after `translate`, `rotate` and `scale` (CSS Transforms 2 §6.1, LLP 1055.000 D5). Lengths carry CSS absolute units such as `px` or `in` (or `0`), angles carry `deg`/`rad`/`grad`/`turn` (or `0`), and arguments are comma-separated. Use `perspective`, `translate` (for percentages or z), `rotate` (for 3D axes), and `transform-origin` (for SVG's `rotate(a cx cy)`), or bind the individual rows. SVG elements keep SVG's grammar and bound strings. |
| Component `contract` assertions | Authored `test` blocks exercised by the driver |
| `provide theme = value` around view children | Component `provide` section, wrapper component if needed |
| `items[0]` | `first(items)` or `items.at(0)`, an option to `match` |
| `items.map(x => Row(...))` | Keyed `for` with `Row(...)` in its body |
| `{ title: value }` | Declared record constructor |
| `[...xs, x]` / `xs.push(x)` | `xs.concat([x])` / the same, assigned: `xs = xs.concat([x])` |
| `{...old, title: value}` | `Shape(old, title=value)`, with the record's declared shape |
| `if name` for a string | `if name != ""` |
| `selected.title` when optional | Exhaustive `match selected` |
| `press={() => save()}` | `press=save` or `press=save(captured)` |
| Copying an action's statements into another | Call it: `arrive(path)`; the callee runs in the same commit |
| A helper that reads a slot its caller just assigned | Pass the value: `follow(next)` (`analyze-read-after-assign`) |
| `button press=add` with no child, or only an `image "symbol:…"` (`lower-button-unlabelled`) | Its words in it (`text "Add"`), or `aria-label="Add"` on a symbol-only button |
| A `button` inside a `button` (`lower-nested-button`): a press is the inner one's alone, but the outer's accessible name reads both ("Note Listen") | A `row` of the outer's content as one `button` (`flex=1`) and the inner one beside it |
| A heading at the top of a route's content that says its `header` heading again, which shows twice under the iOS bar (`lower-title-twice`) | Drop it; the bar's title names the screen. A heading below names a section: `text "Results" role="heading" aria-level=2` |
| An SVG `use` whose literal `href="#id"` targets a `foreignObject` or a subtree containing one (`lower-svg-use-foreign-object`). Only unconditional literal SVG ids from one source definition resolve. Repeated copies must all contain a `foreignObject`; a conditional copy, a copy without one, ids from different source definitions, dynamic hrefs and dynamic ids stay quiet. References inside the target are not followed | A `foreignObject` draws nothing through `use`. Place it directly in the SVG for the web; native hosts refuse it. For content on every host, position an ordinary box over the SVG |
| A list and its detail (or a form) swapped by `if showingDetail` / `else` or complementary sibling `if`s (also with the same viewport-only `or` term), each with its heading, at the top of the view or inside a route; or pages named by one state, `page == "detail"`, in three arms or sibling `if`s or more, with or without headings (`lower-screen-by-state`). A tab bar's state, a radio group's, and a slot component's choice of how to wrap its `children` (the same content in a canvas or a plain scroll) stay quiet | Each screen a route: `routes`, a row that `push`es its detail, `back` to return; the web gets Back, reload and links, and a wide window the split where the list's route asks, `navigationSplit="split"` (`contract vocab screen`) |
| A box's border side with a positive written width and no written line style, including an affected arm of a class choice (`lower-border-unstyled`); CSS draws no line. A shorthand that omits its style resets it to `none`; an omitted width resets to 3px, so `border="#ccc"` also warns. Colour longhands alone, zero widths, deliberate styles (including `none` and `hidden`) and native controls stay quiet; bare buttons and fields are checked | Add `border-style="solid"` for all four sides, or the affected side's `border-top-style="solid"` (and likewise right, bottom or left). For a width from a conditional class, add the style inside the class named by the warning, preserving the other arm. A shorthand can say both: `border="1px solid"` before the colour |
| `column padding=24 width="100%"`, as wide as its parent's content plus the padding: it runs past the screen's right side (`lower-width-padding`) | Drop the width (a block or a stretched flex item fills its parent), or `box-sizing="border-box"` |
| An absolute width ceiling containing scalable text stays bounded at accessibility sizes (`lower-text-px-width`). The lint follows `width` and `max-width` through their bounds: a fixed maximum alone caps growth; a minimum alone does not. A fixed minimum can override a smaller cap, but a growing or unknown minimum makes the lint stay silent. Absolute lengths include numbers, px, pt and absolute `calc()`; `em` is fixed against an authored absolute font. Flex can supersede width on a row’s main axis; zero grow with an auto basis keeps its ceiling, and flex does not size a column child’s width. Effective classes, declaration order and parent direction count. Unresolved classes and uncertain sizing stay silent. A computed display leaves the node uncertain but its children are still checked; known-hidden subtrees are skipped. Text in absolute or fixed positioning, popovers and dialogs is checked inside that subtree, without counting against enclosing boxes. Text inherits the platform root font. Native Apple controls use the Apple control font, which can scale with Dynamic Type; web controls inherit, and Linux control defaults are fixed. An absolute font size stops scaling within that boundary; `inherit` and `unset` use the parent font even on controls. The warning reads lowering’s grouped-list typography and checks layout boxes containing text runs or text fields, including HTML inside SVG `foreignObject`; an inline run’s own width does not constrain its paragraph | Express the width and its bounds in `rem`, such as `width="3rem"` or `max-width="3rem"`, so they follow the root font, or let the content determine the width |
| `text "Results" aria-level=2`, a level with no role, which is no heading to a screen reader on any platform, gets no heading style and is not the iOS bar's title (`lower-level-without-heading`) | `text "Results" role="heading" aria-level=2`; `role="heading"` alone is level 2 |
| `column role="dialog" aria-modal=true` for a modal you lay out (`lower-dialog-role`) | A sheet, a route with `navigationPresentation="modal"` ([a navigation stack](recipes/navigation-stack.md)); a confirmation is `dialog role="alertdialog"`, opened with `showModal(id)` |
| `image "symbol:heart" -exact-tint-color="-exact-secondary-label"`, which Apple draws in the text colour: a symbol is drawn in its `color` on every host, and `-exact-tint-color` colours a raster image or a native button's face (`lower-symbol-tint`) | `image "symbol:heart" color="-exact-secondary-label"` |
| `` `${n} cards` ``, which reads "1 cards" (`lower-count-plural`) | The noun chosen by the number: `` `${n} ${n == 1 ? "card" : "cards"}` `` (`contract vocab plural`) |
| `for p in posts` with `users.filter(u => u.id == p.userId)` in the row: every update walks posts × users, about 100 ms at 1,000 × 1,000 on a Mac (`lower-row-lookup`) | Join it in the data module: the source gives each post the field it reads (`userName`). A `derive` evaluates a small view-only join once per change of its inputs (per instance for a child derive), still subject to the list-step bound |
| `for t in tokens` with an offset `tokens.slice(0, tokens.indexOf(t))…` in the row, or a `fn` that walks the list it is passed: each row's work grows with the list, and past 65,536 steps that binding is unset (`lower-row-own-list`) | Count it once in the data module: the source gives each token the field it reads (`at`) |
| `RoundButton(label="Start quiz", …)`, cut to "Start q…" in its 80-point circle (`lower-round-button-label`) | The circle is for a word (Start, Stop, Lap); a screen's main action of more words is `button buttonStyle="filled"` with its `text` (`recipes/content-design.md`) |
| `now = performanceNow()`, then `now` read in the same action (`analyze-read-after-assign`) | Bind it and read the local: `let stamp = performanceNow()`, `now = stamp`, then `stamp` |
| A child owning a `resource`, `mutation` or `task` used under a `for` over data or in a virtualized list (`type-child-resource`) | Put the resource family, mutation or shared task in the enclosing screen and pass its answer or action to the rows |
| `fontSize`, `radius`, `resizeMode` | `font-size`, `border-radius`, `object-fit` |
| `width=20px` | `width=20` or `width="20px"` |
| Unbounded `scroll` | Real height/max-height or flex in a bounded layout |
| `state item = none` with no usable type | Declare it (`state item: option<Item> = none`), or rethink whether it is mutable state |
| `let next = …` where `next` is already an action, state or other name (`type-let-shadow`) | A name of its own: `let revised = …` |
| `let op = ""`, then `op = "tab"` in a branch (`type-let-reassign`) | Choose the value where it is bound: `let op = key == "Tab" ? "tab" : "insert"`; or a `state` |
| `mutation exported` and `action exported` (`type-duplicate-name`) | One name per declaration: a component's props, states, derives, resources, mutations and actions share names (`action fileSaved`) |
| Dynamic navigation template | `path("route", args…)` |
| Unconditional per-frame app work | CSS/presentation motion where possible; a frame task gated on the state that needs it (`task fly when flying`) |
| An always-on `every` that checks whether a toast expired | `task hide when toast != "" key=toastUntil` with `after(ms, clear)` |
| Add a function because it exists in JavaScript | Check the roster or put the operation in the data module; `len`, `xs.reduce(…)`, `xs.find(…)`, `push(xs, x)` and their kind are refused naming what to write |
| `background-color: "Canvas"` in a `style` | `background-color="Canvas"` (or nothing: an unset background is the platform's) |
| `change=flip(t.id)` on a checkbox, `action flip(id: string)` | The event appends its payload: `action flip(id: string, checked: bool)` (the refusal spells it) |
| Two `send`s to one mutation in one action | One combined request, a mutation per request, `mutation … queue` to run both in order, or `mutation … parallel` to run both at once |

What compiles and then misbehaves (an image tile at its intrinsic size, native bars
the agent does not show, a back gesture refused) is in
[the pitfalls list](agent-pitfalls.md), with what to do about each.

Do not “repair” a refusal by adding a compatibility alias to the compiler. A
new language or host feature is a separate, explicit implementation decision.
Repository repair loops are capped at three rounds; report a remaining blocker
with the diagnostic and evidence rather than silently weakening the result.

## Completion criteria

Before reporting an app change done:

- The intended Contract and imported files compile; required data sources exist.
- Complete examples use current syntax, including inferred effects and provider sections.
- The app was built for every affected runtime surface required by repository policy.
- The requested interaction was driven, with state/log/layout evidence as appropriate.
- A reference design is matched in structure, controls and hierarchy, not pixels:
  native controls set their own metrics, so stop when it reads as the same app.
- Authored tests and relevant checks pass, or remaining failures are named accurately.
- Formatting and line caps hold; no generated artifacts or unrelated work entered the commit.
- The result states what changed, how it was verified, and any actual platform limitation.

For learning, continue with the [human guide](contract-for-humans.md). For exact
syntax and vocabulary, use the [grammar reference](contract-grammar.md). For a
new feature, start from the corresponding compiler fixture rather than memory
of JavaScript or the predecessor's Contract language.

## CSS layout and painting

CSS overflow accepts `visible`, `hidden`, `clip`, `scroll`, and `auto`.
`clip` clips without a scroll container or the zero automatic minimum size of `hidden`. `auto` clips and
permits scrolling, with indicators shown only when content overflows. A visible
axis beside hidden/scroll/auto computes to auto, as on the web. Beside `clip` it
stays visible: `overflow-x="clip"` clips sideways overflow and leaves what
overflows below showing, with square corners. Because `scroll` defaults to
`overflow-y: auto`, an unsaid `overflow-x` computes to `auto` on graphical
hosts, so it scrolls on either axis whose content overflows (the terminal
scrolls vertically and clips sideways); write `overflow-x="hidden"` to keep a
vertical `scroll` from scrolling sideways by touch or wheel.

`filter` on a box or an `image` takes CSS's functions in order (`blur`,
`brightness`, `contrast`, `drop-shadow`, `grayscale`, `hue-rotate`, `invert`,
`opacity`, `saturate`, `sepia`): `image "assets/logo.png" filter="brightness(0.6)"`
dims a logo. The element and its content are drawn, then filtered (Filter
Effects 1 §12); the web, macOS and iOS draw it, and Linux draws it unfiltered
for now (SVG Gallery's `fx-box-filter` and `fx-image-filter`). `url(#id)`
naming an SVG `filter` works on SVG elements everywhere, but on a box or an
image only on the web: Apple does not take it there yet (LLP 1055.000 §0).
In `drop-shadow()`, an omitted colour or `currentcolor` uses the element's
`color`; the colour may precede or follow the two or three lengths.
On iOS and tvOS a `filter` that is only `opacity()` multiplies the box's own
opacity, with CSS `opacity` and the press and hover fades, so its content is not
redrawn into a filtered picture. Any other chain, except a lone `drop-shadow()` (the
layer's own shadow), draws the box's content as a picture and filters that.

`backdrop-filter="blur(8px) saturate(1.14)"` filters content behind a box;
the two functions may appear in either order. On macOS it samples only the
parent's subtree: the parent's own paint and earlier siblings. Content behind
a clear wrapper can therefore show through sharp. Make the glass a direct
sibling of the content it covers, including a scrolling list. iOS and tvOS
draw the system blur approximation described in LLP 1053.000 §3.

`-exact-glass-tint` tints the glass of a box with `backgroundMaterial="glass"` or
`"glass-clear"`: `-exact-glass-tint="rgba(232,192,99,0.9)"` is a gold button,
`"rgba(10,12,16,0.55)"` a dark panel. It is a colour resolved in the box's colour
scheme (`light-dark()` and the platform colours work). iOS and tvOS 26 set it as
`UIGlassEffect`'s `tintColor` and macOS 26 as `NSGlassEffectView`'s; unset, these
hosts leave the glass untinted. A `background-color` is painted behind their glass,
not into it.

On iOS and tvOS a glass that a person's input adds to a `glassGroup` grows out of the
nearest glass within the group's spacing, and one that input removes is drawn back into
it; with no glass within the spacing it materializes or dematerializes in place. A glass
that arrives with its group, or that data or a timer adds or removes, appears or vanishes
at once, as does every glass under Reduce Motion, the agent's frozen clock or an authored
`animation`. On the Mac a glass appears and vanishes at once.

The painted hosts (Android, Windows and Linux) draw the material's tint plus a
backdrop blur, without Liquid Glass refraction or specular highlights. With no
background colour, `"glass"` uses `#ffffffb3` in light appearance and `#262629b3`
in dark, with a 20 px blur; `"glass-clear"` uses its lighter table tint and a 10 px
blur. `-exact-glass-tint` replaces the table's tint. An authored nontransparent
`background-color` replaces that tint instead; the blur remains. Android before
12 draws the tint without the backdrop blur. The web also draws a tint and blur,
with `-exact-glass-tint` in place of the table's tint unless a `background-color`
overrides it.

On iOS and tvOS 26, glass reacts to a touch when its box has a `press` and is not
disabled; `glassInteractive=false` turns that off on a pressable box and
`glassInteractive=true` turns it on for one without a press. Other hosts ignore
`glassInteractive`. Neither it nor `-exact-glass-tint` applies to a native button,
whose glass is its `buttonStyle`'s.

`flex` accepts CSS `none`, `auto`, `initial`, `unset`, a basis, or
`<grow> [<shrink>] [<basis>]` (including `flex="0 1 auto"`). Numeric bindings
keep the `n 1 0%` meaning. `flex="initial"`, `flex="unset"` and a conditional
binding's `none` arm (including a conditional class's absent row) restore
`0 1 auto`; the CSS keyword `flex="none"` means `0 0 auto`.
Shorthands may be literal choices; computed strings are refused. A scroller
with `min-height=0` and positive shrink fits under a bounded flex column.

`display="grid"` takes `grid-template-columns` and `grid-template-rows` as
CSS track lists: px, the absolute lengths `in`, `cm`, `mm`, `Q`, `pt` and `pc`
(as px), `rem`, %, fr, `auto`, `min-content`, `max-content`, named lines,
`fit-content(px, an absolute length or %)`, `minmax()` and `repeat()` (fixed counts, `auto-fill`,
or `auto-fit`). Track lengths also accept `calc()`, `min()`, `max()` and
`clamp()` over px, absolute lengths, `rem`, % and viewport units (`vw`, `vh`, `vmin`, `vmax`, `svw`,
`svh`, `lvw`, `lvh`, `dvw` and `dvh`, not container units),
including inside `minmax()` and valid repetitions:
`grid-template-columns="repeat(auto-fill, minmax(min(100%, 12rem), 1fr))"`.
Percentages use the grid's content box in that axis; when it is indefinite,
they act as `auto` during intrinsic sizing and resolve against the resulting
size. Negative calculated sizes clamp to zero. The wire and web use equivalent
canonical CSS, so whitespace and simplified expressions may differ from the source.
Calculated `fit-content()` limits, other length units (`em` among them), `var()` and `env()`
remain unsupported here; `grid-auto-columns` and `grid-auto-rows` are not yet
Contract attributes. See [CSS Grid's track sizing](https://www.w3.org/TR/css-grid-2/#track-sizes).

### Viewport and container units

Dimension rows (width/height, their min/max, padding/margins, offsets and
border radii) accept `vw`, `vh`, `vmin`, `vmax`, and `svw/svh/lvw/lvh/dvw/dvh`.
On native, all viewport variants follow the window: small, large and dynamic
viewport sizes coincide and update on resize. On iOS and the Mac every viewport unit
is the window's wherever it is written, never a sheet's or a pane's: on the Mac a
list's column beside its detail, the detail's pane and a page beside a sidebar all
read the window's width, as `exactViewport().width` and `@media` do. A view embedded
in another app's window reads its own size. On the web, browsers resolve
`vw`/`vh` against the large viewport and the other variants against CSS's
small/large/dynamic viewports. Font size, line height, letter spacing, text indent,
gaps, border widths, border spacing and shape margin accept these units too.
Dimension rows also accept the container units `cqw`, `cqh`, `cqi`, `cqb`,
`cqmin` and `cqmax`, alone or in a math function: a share of the nearest
content owner's content root on each axis its host fixes,
else of the small viewport (LLP 1123 D16). The text and spacing rows above take
them too, against the same content root and again when it resizes; custom properties
and inset overrides refuse them. The web writes them as CSS's, which resolve against the
small viewport until a content root declares a container there, and leaves an
SVG attribute in one unwritten.
Inherited font sizes and lengths in `em` follow the resolved font on resize.

A route beside a native tab sidebar can be narrower than `100vw`. In a padding
calculation, `calc(100vw - 100%)` is the window width less the containing block's
width, not a leading-bar inset: a sheet or a trailing rail can also narrow it.
Do not infer the side of a bar from the width difference.

### Length calculations and safe areas

Dimension rows also take `env(safe-area-inset-top|right|bottom|left)` and CSS's
`calc()`, `min()`, `max()` and `clamp()` over px (and in/cm/mm/q/pt/pc/ch/lh),
percentages, those insets, viewport segments and viewport lengths. Functions
can nest, add or subtract lengths, and multiply or divide by a number:
`padding-bottom="clamp(15px, env(safe-area-inset-bottom), 60px)"`,
`bottom="calc(clamp(15px, env(safe-area-inset-bottom), 60px) + 59px)"`,
`width="min(50%, calc(100vw - 2 * env(safe-area-inset-left)))"`.
`clamp()` takes `none` for either bound (`clamp(none, 20px, 50px)`). CSS's
order is `clamp(MIN, VAL, MAX)`. Put the preferred value in the middle.
Native hosts resolve percentages during layout and update calculations when
insets or viewport dimensions change. The web uses CSS functions directly.
The insets are the document's: on the web the browser's, and on a native host the
device's under `viewport-fit="cover"` and 0 under `auto`, even on iOS when a root
`tablist` or navigation stack takes the whole screen; there a box at the root that
pads with them stays under the status bar
([pitfall](agent-pitfalls.md#native-presentation-and-navigation-ios)).
On the web JS target the root element's `viewport-fit` and `interactive-widget` are
literals: the page's HTML fixes the viewport policy before the app runs, so the build
refuses a computed one (`interactive-widget=(open ? "resizes-content" : "resizes-visual")`).
`var(--exact-safe-area-inset-top|right|bottom|left|start|end)` is the safe area at the box's
final border-box edge, a term in the same places as `env()` (LLP 1123 D9). Inside a content
owner it measures how far that edge reaches into the unsafe area (status bar, navigation bar
and large title, tab bar, bottom toolbar, home indicator, sheet edges). An edge inside the
safe region reads `0`. Outside every owner it is what the page itself reaches
under: on iOS and Android the screen's status bar and home indicator or gesture bar whenever
a root stack or `tablist` fills the screen, even where `env()` is 0. On the web it inherits
`env(safe-area-inset-*, 0px)` from `:root` (0 at a sheet's top,
0 at the bottom above a root bottom `tablist`). It takes an optional length fallback (applied
when unavailable, such as `-start`/`-end` on the web), and follows bars as the host lays them
out. It is read only: a box changes what its subtree reads by taking the band
(`-exact-safe-area-ignore`) or adding to it (`-exact-additional-safe-area`).
A box may also declare its own custom property, `--name="<length>"`, on the node or
in a `style` class. The name must not start with `--exact-`. A length in its subtree reads
the property as `var(--name)` or `var(--name, 5px)`, and the nearest node that declares
the name gives the value. A value's `var()`s are substituted where it is declared, so
`--hero-top="var(--exact-safe-area-inset-top)"` keeps that node's inset for its
subtree. A value is a length: no container unit, and no `env()` with a fallback.
At run time, a property in a cycle, or one whose value reads a name no ancestor declares
and gives no fallback, is invalid, and a `var()` of it takes its fallback. The compiler
refuses a `var()` with no fallback whose name no node of the app declares and no design
token has (`forma-unknown-token`), and warns `lower-var-undeclared` at one that gives a
fallback.

Raw native-target observations (LLP 1123 D9) read a native view's current `safeAreaInsets` in
that view's coordinates.

- `var(--exact-owner-safe-area-inset-<side>)` reads entry 1 of the owner's native chain
  (`UIViewController.view.safeAreaInsets` on iOS, iPadOS and tvOS; `NSView.safeAreaInsets` on
  macOS), including its bars and any Exact contributions written to that controller or view.
- `var(--exact-<kind>-safe-area-inset-<side>)` names the nearest chain entry of kind `owner`,
  `parent`, `tab`, `split`, `column` or UIKit's `navigation`.
  `var(--exact-native-<n>-safe-area-inset-<side>)` reads the 1-based chain entry.
- `var(--exact-<relation>-safe-area-inset-<side>)` reads a relational target.
  Apple hosts can report `presenter`, `session`, `root` and `window`. macOS also reports
  `window-content` and `screen`. UIKit reports `tab-content` inside a `UITabBarController`
  on iOS, iPadOS and tvOS 26 or later.
- `var(--exact-system-minimum-layout-margins-inset-<side>)` reads the owner controller's
  `systemMinimumLayoutMargins` on iOS, iPadOS and tvOS.
- `var(--exact-target-<name>-safe-area-inset-<side>)` reads a named target registered inside
  the ExactKit package on iOS, iPadOS and macOS.

Raw reads are independent of the reading box's frame, so they work inside a route without
`-exact-safe-area-ignore` and avoid `lower-value-moves-reader`. The current inset can be 0 in a
centered iPad form sheet. In paired search results, UIKit's raw bottom inset can include the
keyboard and toolbar search field while Exact adjusts the ordinary layout band. Lowering
refuses raw reads in `-exact-additional-safe-area` and `-exact-safe-area-padding`, and in the
sizes (`width`, `height` and their `min-`/`max-` forms), padding, margins and border widths
declared in the same element or style that sets `-exact-safe-area-bar` to an edge
(`lower-reservation-reads-raw`, LLP 1123 D5).

Android, Linux, Windows, web and terminal use the supplied fallback for these reads (LLP 1123
D17). With a web target, omitting the fallback warns `lower-web-unavailable-read`. A fallback
that reads the box's own inset can still warn `lower-value-moves-reader`.

`var(--exact-keyboard-inset-top|right|bottom|left)` is how far the docked keyboard
reaches into the box from that edge, and
`var(--exact-keyboard-undocked-inset-top|right|bottom|left)` is the same reading that
also follows an undocked keyboard. Both take a fallback, which applies where the
reading is unavailable: `padding-bottom="var(--exact-keyboard-inset-bottom, 8px)"`.
UIKit's default keyboard guide composes as
`max(var(--exact-keyboard-inset-bottom), var(--exact-safe-area-inset-bottom))`.
On iOS and Android these follow the software keyboard. A dismissed or unreported keyboard
gives `0px` on native hosts, including desktop. An unplaced top-layer box takes the fallback.
On the web, `--exact-keyboard-inset-bottom` reads `env(keyboard-inset-height)` where the browser
supplies it. The fallback covers browsers without that value, the other edges and all
`--exact-keyboard-undocked-inset-*` readings. For the document's own keyboard rectangle in layout
viewport coordinates, CSS VirtualKeyboard API's
`env(keyboard-inset-top|right|bottom|left|width|height)` is also supported (resolving to `0px` on
native hosts while the keyboard is dismissed or outside the layout viewport, and emitted verbatim
on the web).

On Android a bar of your own needs neither `cover` nor a negative margin: a box whose
edge touches an edge of the page paints its background (colour and gradients, not border,
shadow or content) into the band beyond it: the status bar, the navigation bar or a cutout. It does so only
where its corners are square, no ancestor clips or scrolls it, and nothing scales, skews
or rotates it. Layout and `env()` do not change, and under `cover` there is nothing to
reach.

On the web a route's bar pads its top by the route's top inset and its sides by
`max(16px, var(--exact-safe-area-inset-left/right))`, so its title and Back
clear the status bar and side bands under `viewport-fit="cover"`; `padding` or
`padding-top` on its `header` replaces that padding. The bar pads by no top inset
on a route that says `navigationBar="none"`, that is nested below an opaque outer
bar, or that the browser shows as a popover.
What follows a transparent bar reads the bar's height, which holds that inset.

Use `var(--exact-bar-inset-start)` and `var(--exact-bar-inset-end)` for the width of navigation beside the route. The reading box’s direction determines start and end. On iPad a tab sidebar beside the route counts, and on iPhone Duo a visible tab rail counts, even when it occupies the device’s side inset. A side without a bar reads `0px`, as do both sides on other hosts. A split column reads the bar on the edge it adjoins. A drawer over the route and a sheet’s own margin contribute zero.

In a left-to-right box, `padding-left="max(10px, calc(22px - max(env(safe-area-inset-left), var(--exact-bar-inset-start))))"` leaves 22 points where both insets are zero and 10 where either reaches 12 points. For the same physical left padding in a right-to-left box, use `--exact-bar-inset-end`.

The host lays each native route out in its content root, the route's area less its safe area
(LLP 1123 D3). The route keeps its authored padding, so `padding-top=16` under a 106-point
bar puts the content at 122. On an edge the route clears, every box whose final border-box
edge stays clear of the band reads `var(--exact-safe-area-inset-<edge>)` as 0. If the route
ends at 810 in an 844-point viewport, an absolutely positioned child at `bottom="-12px"`
relative to the route ends at 822 and reads 12 on that edge. A scroller at the route's top or bottom
reaches into the band there and takes it as its content inset. One that starts where the band ends,
below a box laid out in the band (a list under a header that fills a title bar the page covers), is
not at the route's top and stays in its own box. So does a box with only a background colour
that such a box lays out in the band, as a hairline along that header's bottom: it paints where it
lies. `-exact-safe-area-ignore` on
the route or a box inside it takes the band back:
`container` for every edge, `container top` for one, `keyboard` for the keyboard's region. A
box that takes an edge is extended to the band's outer side and reads the band's depth there,
so it pads its content clear of the chrome with `padding-top="var(--exact-safe-area-inset-top)"`.
A header the bar replaces takes no space.

A reply bar whose field should sit 40 points from the screen's bottom can use
`padding-bottom="max(6px, calc(40px - var(--foot, 0px)))"` when `--foot` measures the band
already cleared below the bar. Declare `--foot="var(--exact-safe-area-inset-bottom)"` where
that band is readable. A native route that keeps its bottom safe area reads 0 there.

- If the native route already clears the session's bottom band, capture on an ancestor
  outside every content owner whose border box reaches the band's outer edge. A full-height
  `main` or a stack-holding `tabpanel` can capture it where the session's band reaches that box.
  A scroller can capture on the same condition. Native scroll reach can extend its view past
  its border box, so use an ancestor if the border box falls short of that edge. A
  direct-content `tabpanel` clears its own band when the host gives it a content root (LLP 1123
  D2). It can take and pad its bottom edge the same way as a route to capture its own band.
  On Android, the panel's keyed route children have content roots. A session capture
  measures the home indicator or gesture band. A route's own band can differ when a tab bar,
  toolbar or sheet changes what it clears.
- To reserve and capture the route's own band, add `bottom` to its ignored edges
  (`-exact-safe-area-ignore="container top bottom"` if it already ignores `container top`).
  Set `padding-bottom="var(--exact-safe-area-inset-bottom)"` and `--foot` on the route.
  Use `box-sizing="border-box"` with an explicit height, or
  `position="absolute" inset=0` with automatic height, to fit the padding inside the route.
  An explicit `height="100%"` with `content-box` adds the padding beyond that height.
- On Apple hosts, `var(--exact-owner-safe-area-inset-bottom, var(--foot, 0px))` reads the owner
  view's current `safeAreaInsets.bottom` and uses `--foot` where the raw read is unavailable.
  For subtraction, use this expression when the reading or fallback matches the cleared band.

On web, use the route padding above if a full-height route has yet to clear the band, including
when a raw owner read falls back to `--foot`. The browser can report a bottom inset under either
`viewport-fit` policy (LLP 1123 D1, D17). If a full-height route reaches the viewport bottom
with a 34px inset, subtracting `--foot` before reserving the band leaves the field 6px from
the bottom. Reserving it once leaves 40px.

To extend the reply bar's background into the band, keep the route's bottom safe area and
remove any route padding used to reserve that band. Put `-exact-safe-area-ignore="container bottom"`
on the bar and pad from the outer edge with
`padding="8px 12px max(40px, calc(6px + var(--exact-safe-area-inset-bottom)))"`. The web host
writes no CSS for `-exact-safe-area-ignore`, so lay the bar flush with the viewport bottom.
The field stays 40 points up for a band of up to 34 points and at least 6 points clear for
a deeper band.

In an Android sheet, the route clears the visible grabber and the header that the
sheet's bar replaces. This clearance moves the origin of an absolutely positioned
child. On iOS, when the replaced header is followed by a list that takes the top
inset, a sibling at `top=0` starts at the route's top edge. To position an overlay
from another view's `frame()` on both hosts, place a 1-by-1 view with `position="absolute"`,
`left=0` and `top=0` beside the overlay, with `pointer-events="none"` and `aria-hidden=true`.
Subtract that view's frame origin from the anchor's frame origin. The route's
own `frame()` measures its border box, including the area behind the chrome.

The route's `background-color` already fills under the bars. For a background or
picture under the bar:

- At the route's top, take the band on the box that paints:
  `-exact-safe-area-ignore="container top"` and
  `padding-top="var(--exact-safe-area-inset-top)"`. Its background reaches the
  screen's top and its content starts below the bar; the boxes after it stay where
  they were. Reading a box's own inset where that length moves the box itself (its
  `margin` or `relative`/`absolute`/`fixed` inset on that edge, a centred or
  end-aligned box on that axis, or a box an ancestor or content-sized route sizes to)
  warns `lower-value-moves-reader`. A read that only the web can reach is not warned,
  because browsers resolve the property by CSS inheritance.
- Where a scroller fills the route's width: on iOS it reaches the display's sides unasked,
  as UIKit's does, its indicator outside the iPhone Duo's side bar and its content clear of
  it. `-exact-safe-area-reach` sets the sides it reaches on: `auto`, the default, `none`, or
  edges such as `left`. Padding around the scroller, a border or rounded corners on it, or a box around it
  that clips keeps it in its own box. A vertical scroller that reaches the sides and
  does not scroll sideways (no `overflow-x` of `auto` or `scroll`, content no wider
  than it, no side `-exact-scroll-content-inset`, no transform, filter, clip-path or
  mask, and no bar of its own on a side) passes the side bands to its content: a
  horizontal scroller inside it reaches them too, a box with
  `-exact-safe-area-extend="left right"` mirrors its picture into them, and a box with
  `-exact-safe-area-reach="left right"` paints under them (a box with only a background
  colour and reach left at `auto` keeps its box). On macOS a classic scrollbar's gutter
  stops the pass on the right in LTR and on both sides in RTL. To lay the scroller's
  content itself across the side bands instead, take them on the route
  (`-exact-safe-area-ignore="container left right"`) and inset the rest of the content:
  `padding-left="var(--exact-safe-area-inset-left)"`, and the same on the right. The
  sides are zero on an upright phone, so check such a screen with a side inset: an
  unfolded iPhone Duo or a phone held sideways.
- Where the route's scroller starts at its top (a list under a large title), take the
  top on the scroller and pad its first box: `-exact-safe-area-ignore="container top"`
  on the scroller, and `padding-top="var(--exact-safe-area-inset-top)"` with
  `-exact-safe-area-track="observed-max"` on the hero (reading it live in a vertical
  scroller under a large title warns `lower-safe-area-observed-max`). The scroller then
  starts under the bar, at its start the hero's background reaches the screen's top
  and its text rests below the bar. On the route alone, the scroller still insets its
  content by the bar. `navigationBar="transparent"` does the same and also hides the
  bar's background until the content scrolls under it.
- To adjust a native scroller's insets or indicators directly (LLP 1123 D14), write
  `-exact-scroll-content-inset` (1–4 signed lengths), `-exact-scroll-inset-adjustment`
  (`automatic | scrollable-axes | always | never`),
  `-exact-scroll-vertical-indicator-insets` and `-exact-scroll-horizontal-indicator-insets`
  (1–4 signed lengths), and `-exact-scroll-indicator-adjustment` (`auto | none`).
  Under `auto`, UIKit places the indicators unless authored insets or Exact's own
  clearance require an override. AppKit adds the occupied depth to the authored
  indicator insets. Under `none`, only the authored indicator insets apply.

To know the area a box drawn across the whole route covers, measure that box
with `resize=<action>` (as `resize=fit` below), not the route or
`exactViewport()`: a route's outer box can span the window while its content
clears a bar.

A box outside every route clears the status bar with
`padding-top="var(--exact-safe-area-inset-top)"`, or by capturing
`--status-top="var(--exact-safe-area-inset-top)"` on the root and placing the
box with `top="var(--status-top)"`.

`-exact-safe-area-aspect-fit` takes `none` or a ratio written as `aspect-ratio` writes one
(`auto` and a ratio that is not finite and positive are refused). On iOS and tvOS it
claims the window's aspect-fit guide, and the root is laid out in the guide's rectangle at
that ratio, while the viewport and the safe-area insets stay the window's. Write it only on
the app's first root, with a literal `viewport-fit="cover"` on the same root, and not on a
navigation root. Elsewhere the build refuses it (`lower-attr-value`). The web writes no CSS
for it. A window has one claim: a second session's first root keeps the whole view.

Sizes, padding and radii clamp negative results to zero; margins and insets keep
them. `env(titlebar-area-x|y|width|height)` is the title bar beside a Mac window's
traffic lights under `viewport-fit="cover"`. It is zero in full screen or while the
session's toolbar fills the title bar. Once navigation history retains a toolbar,
it stays (LLP 1115.000, retention as built). In a single-location app, a root header
can bring a toolbar before history retains one; it goes away when that header hides
or its route says `navigationBar="none"`. Routes that all withhold their bars before
history retains a toolbar bring none; an authored toolbar or sidebar can still
supply one. With no toolbar of the session's own, `"display_override": ["window-controls-overlay"]`
in `app.json` gives the page the platform's tall title row and its title-bar area,
routes or not. The row's empty ground drags the window. Under the title bar, in that row
or under `viewport-fit="cover"` alone, a standard native button and any visible
`app-region="no-drag"` box never move the window and take their own clicks and drags
(nested `app-region="drag"` regions stay draggable). On macOS 27 a painted box there
without `app-region="no-drag"` takes a click or double click without zooming the window,
while a drag from it moves the window and presses nothing, and the Mac agent refuses a
held contact's `move` from it; a report on macOS 26.6 has an unmarked painted click lost
without the row, so mark custom title-bar controls `app-region="no-drag"`. A `dblclick`
listener on a box there, or on one of its ancestors, runs instead of the window's own
title-bar action (zoom, minimize or fill); ground with no listener keeps the action the
person set.
Elsewhere the area is undefined, so give it a fallback (`contract vocab titlebar-area`).
A length's `var()` can name a design token, a defined host observation (`--exact-*`) or an
author's `--name` property. Length calculations require a unit where a length is expected,
including `0px` for zero, and reject `em`. Multipliers and divisors can be unitless.
Calculations are limited to 32 values and 32 levels (LLP 1001 §2, "Comparisons").

`translate` takes one or two lengths, each in px, `rem`, a viewport unit (`vw`, `vh`, `vmin`, `vmax`,
`svw`, `svh`, `lvw`, `lvh`, `dvw`, `dvh`), a percentage of the box's own border box, or a `calc()`
of px/`rem`/`%` or a single viewport unit and `%`, plus an optional z length in px, `rem`, or a
`calc()` of the two, as CSS's does: `left="50%" top="50%" translate="-50% -50%"` on an absolute box
centres it, a percentage follows the box's size, `rem` resolves against the root font size and
viewport units against the viewport size (both update when the environment changes, including
transitions and springs), and `translate="calc(1rem - 4px) 0px"`, `translate="calc(50% - 12px) 0"`
or `translate="0 calc(50svh - 25%)"` combines them. Transitions interpolate the length and the
percentage separately, as CSS interpolates a `calc()`, so any two values interpolate (`@keyframes`
takes px and percentages only). Container (`cqw`..`cqmax`), `em` and `env()` lengths, mixing a
viewport unit with px, `rem` or another viewport unit, viewport lengths on z, or a
`min()`/`max()`/`clamp()` that does not simplify to those forms are refused.

A box also takes CSS `transform` as a 2D function list (at most 32 of `matrix`,
`translate`, `translateX/Y`, `scale`, `scaleX/Y`, `rotate`, `skew`, `skewX/Y`, or
`none`) as a literal or literal choice, in CSS's grammar (units on non-zero lengths
and angles, comma-separated arguments, no percentage in `translate`, no 3D functions,
no three-argument `rotate`). It composes after the box's individual `translate`,
`rotate` and `scale` rows about `transform-origin`: `T(origin) · translate · rotate ·
scale · transform · T(−origin)` (CSS Transforms 2 §6.1; LLP 1055.000 D5). It draws and
animates in `keyframes`, `transition`, and `animation-timeline` on the web, iOS, tvOS,
macOS, Linux, Windows and Android (on macOS an `iframe`, and a glass in a `glassGroup`,
keep the list's translation, rotation and scale and draw upright; on Android a text field
draws and takes touches with its box, and its view takes the box's translation, rotation
and scale, leaving only a shear upright for its selection handles, magnifier and
accessibility bounds). In `keyframes` and `transition`,
matching primitives interpolate linearly (keeping `skewX`, `skewY` and `skew` distinct),
`none` and shorter prefixes pad with identity functions when no `matrix()` remains,
mismatched suffixes decompose via 2D matrix decomposition, and a singular mismatched
suffix flips discretely at 50% in `keyframes` and starts no transition in `transition`
(CSS Transforms 1 §10, 2 §8). Route-picture `::view-transition-*` parts still take only
`opacity`, `translate`, `scale` and `rotate`.

Transitions animate translate/scale/rotate/transform/opacity, `visibility` (a change to
`visible` flips at the start, a change to `hidden` at the end, gating painting, hit
testing and accessibility on every host; `hidden` ↔ `collapse` snaps), box paint (color,
background-color, border colors, -exact-tint-color, box-shadow), SVG paint/geometry
and pixel heights. `@keyframes` also animates `visibility`. On Apple, numeric `height` transitions work with either
`box-sizing`, without `interpolate-size="allow-keywords"`. An `auto` endpoint
requires that opt-in and `box-sizing="border-box"`; automatic height transitions
require one layout root and no registered content region. `width` and other general layout
properties cannot interpolate yet: native layout is not run per frame.
The diagnostic names this engine limit; `-exact-layout-transition` animates a
change in the laid-out box using the existing measured projection.

`cursor` takes CSS cursor keywords (`pointer`, `grab`, `grabbing`, etc.) and
inherits, including onto SVG elements. Web emits CSS; macOS maps to `NSCursor`
with system artwork stand-ins where needed; the Linux and Windows windows set the
system cursor of that name (with `none` falling back to the default arrow);
Android shows the system `PointerIcon` of that name, or its nearest (`progress`
waits, `not-allowed` is no-drop, `move` is all-scroll and a one-sided resize is
its axis's double arrow), under a mouse or a touchpad, and under a pen above the
screen only where Android shows a pen's pointer icon (Android 14 and later, on a
device that enables it); over an `iframe` or a native view, that view's own
shows, as an iframe's page sets its own; iOS, tvOS and the Linux console ignore
the hint (LLP 1001). URLs are refused.

Omit `font-family` for the platform's font. `font-family` accepts literal CSS fallback lists and choices of them, including
`"Inter, system-ui, sans-serif"` and quoted names. A family declared with
`font` uses its bundled faces; other names are local installed families,
whose own italic and bold faces `font-style` and `font-weight` select by CSS's
matching (a family without the face draws its nearest one, never a synthesized
slant or smear: LLP 1019 §5). Web, Apple and the painted hosts try authored
families in order for each glyph, then use platform fallback. On Android a
bare symbol (no text or emoji selector) takes the first system family that
covers it, in Android's own font order, so it can draw as text or as emoji as
Android would; an explicit selector keeps its presentation.
A string from state or data may also name
an installed or generic family list, as in `font-family=family`. The JS web
target applies it as CSS; macOS, iOS and Linux register session-scoped stacks
and resolve installed faces when the string changes. An invalid list (an
unquoted name that is not CSS identifiers, such as `Arial;` or `1Arial`: quote
it) and `inherit`, `unset` or `revert` leave the family unset, so the text
inherits its parent's family, as the browser does; `initial` is `system-ui`. Runtime strings do
not load font files.
A runtime choice with a bundled-font literal is refused so it cannot silently
select an installed face with the same name; write bundled choices as literals.

A `text` with `selectionchange=act` hears the reader's real text selection
on the web, macOS, iOS, Android and Linux. `action act(s: Selection)` gets `s.text`, `s.start` and
`s.end` in the node's own text ("" at 0, 0 when nothing there is selected).
On web, macOS and Linux, `s.rects` is a list of `Geometry` snapshots for the selected
fragments in viewport space. It is empty when cleared. iOS and Android report an empty list.
`removeAllRanges()` clears the reader selection on web, macOS and iOS, and
`setSelectionRange(id, start, end[, direction])` selects a `text` on web and
macOS using source UTF-16 offsets. Both report changed parts through
`selectionchange`; see [text selection](contract-grammar.md#text-selection).
Drive it with `tap <id> drag <dx> <dy> from <x> <y> mouse`; on iOS, where a
long press or a double tap selects a word of text its author made selectable
(`user-select="text"`), with `tap <id> contextmenu [at <x> <y>]` or
`tap <id> dblclick [at <x> <y>]`, whose reply's `selection` says what was
selected (under `--touch platform`, `tap <id> drag 0 0 press 900` is a real
long press).

For a plain text field on the **web, macOS, iOS, Linux, Windows and Android**, `setRangeText(id, text[, start,
end[, selectionMode]])` replaces its selection or a UTF-16 range. Selection
is preserved by default (`select`, `start`, `end` are the other modes).
Exact deliberately fires one `input` so its action can update the bound
value, with `InputEvent.inputType="insertReplacementText"`. On macOS and focused
iOS fields, a changed value is one undo step; web and Linux add none. That input
type also covers hatch replacements and browser spelling
corrections, so it does not uniquely identify this command. `select` follows
input only when the selection changes. URL inputs trim surrounding ASCII
whitespace. Markdown editors on web and Apple use source offsets and add one
undo step. On Linux, Windows and Android, range replacement requires a plain
field. To edit and preview Markdown there, bind a plain textarea and a
`text markup="markdown"` reader to the same string. The terminal host
refuses `setRangeText`. Field
`selectionchange` reports caret moves through `InputEvent`, and
`beforeinput` reports the proposed edit's `inputType` and optional `data`.
Call `preventDefault()` to reject a cancelable edit; composition events
are noncancelable. See the [form controls](contract-grammar.md#form-controls-radio-inputevent-setselectionrange)
section for host limits.

## Text layout and typography

Book typography is CSS's on every host. `text-align="justify"` fills all but
a paragraph's last line. `text-indent` is a length (`text-indent="1.5em"`,
`text-indent=24`; negative with the same `padding-left` hangs the first line).
`hyphens` is `manual` by default: a soft hyphen (U+00AD, written as the character itself or from data) breaks
and shows a hyphen; `none` ignores it; `auto` also hyphenates by the document's
language on the web and Apple (Linux has no dictionary and breaks only at soft
hyphens). Under `overflow-wrap="break-word"` iOS may break a long word with a hyphen it draws, so text that can
hold an address or a code (a URL, an email, a key) takes `hyphens="none"`: a hyphen inside it reads as part of it.

`text-wrap="balance"` (CSS's `text-wrap-style`, inherited) evens a short
paragraph's lines, for a tooltip, a toast or an empty state's message: the
lines before its first forced break keep their count and break where Chrome's
do, on every host. It balances up to six lines (more, a `line-clamp`, or a
word wider than the box, wrap as usual), moves only the breaks (the box measures as
before, and `text-align` places the lines in it), and `auto` turns it off. `pretty` and `stable` are refused; supported values are `auto | balance`.

`-webkit-font-smoothing="antialiased"` (inherited) draws text as Chrome and
Safari on the Mac do under that property: lighter glyphs, without the stem
darkening the Mac's default smoothing adds. Write it on the root only when the
web app being matched sets it; unsaid, text is the platform's. AppKit draws it
and the web writes it. Linux, Windows, a terminal and the widget and watch
drivers accept it and draw as before, as browsers off the Mac ignore it; iOS
is expected to as well, but has not been measured. `none` and
`subpixel-antialiased` are refused; supported values are `auto | antialiased`.

`text-box` cuts a paragraph's line box to its glyphs (CSS Inline Layout 3 §4),
to centre a label in a pill or line a heading's cap height up with an icon
without padding by eye: `text-box="trim-both cap alphabetic"` trims the first
line down to the cap height and the last up to the baseline. Write the trim
(`none`, `trim-start`, `trim-end`, `trim-both`) and the edges in either order,
or `normal`; the edges are over (`text`, `cap`, `ex`) then under (`text`,
`alphabetic`), and `auto` or a lone `text` sets both (a lone `cap` or `ex` is
refused: CSS's one-word edge also names the under edge). The longhands are
`text-box-trim` and `text-box-edge`. The cut uses the paragraph's own font, as
CSS's root inline box: a smaller run inside does not change it.
`text-box-edge` is inherited, so it may sit on a `view` above; the trim is
not, and goes on the `text`. Exact refuses the trim on a `view` or a `column`
(CSS trims a block's first and last lines, which Exact does not reach yet), on
an inline `text` run, on a `text` that is itself in columns, one included (CSS
trims every column), on a `text` laid out as flex or grid (CSS does not trim
it), and the `ideographic` edges. A later declaration, the node's own over its
class's, overrides an earlier one, and a `?:` choice of literals is refused
only when one of its values would be. A paragraph split across a `view`'s
columns is trimmed at its outer ends only. Every host trims: Apple and Linux
measure and paint the cut, the web writes CSS's own `text-box`.

Multi-column layout is CSS's (LLP 1093). A `view` (or a `text`) with
`column-count`, `column-width` or `columns="12em 3"` flows its content through
columns of one width, separated by `column-gap` (unset, 1em) and an optional
`column-rule="1px solid #ccc"`. `column-fill` is `balance` (the initial value:
columns as even as the content allows) or `auto` (each column filled to the
height in turn). Give the box a `height` and its overflow columns continue
sideways, one per page: that is how a reader pages a chapter, moving the
container by `translate` a page width plus a gap at a time, and reading where
the flow ends with `frame()` of an empty `view` after the last paragraph.
`widows` and `orphans` (2 by default, inherited) keep a paragraph's first and
last lines off a column's edge; `break-before`/`break-after` take `column`,
`avoid`, `avoid-column`; `break-inside` takes `avoid`. On native hosts a box
that has its own height, a background, a border or a shadow, a row flexbox or
a grid, is kept whole in one column where Chrome would split it; the journal
says so once per box. Refused, each saying what to write: `column-span`, page
and region breaks, `balance-all`, dashed or dotted rules, and multi-column rows
on `row` or `column` (CSS ignores them on flex and grid; write `view`).

A text field (`input` of type `text`, `email`, `password`, `search`, `tel`,
`url`, `number` or no type, and `textarea` outside the Markdown editor) is the
platform's own field by default (LLP 1104). On the web it inherits the page's
font, as a CSS reset does; other platforms use their control's own text style.
Its text is its own `color`, else the design's `FieldText`, else the
platform's field ink, on every host: a colour set on an ancestor never tints
it (LLP 1115 D4, LLP 1121 D9). A field of your own (`appearance="none"`) and
the Markdown editor inherit `color` as text does. Disabled and placeholder
appearances are the platform's. To colour
the placeholder, write CSS's `::placeholder` as a block under the field (its
value may compute) or in a `style`; it admits `color` alone, with its own
alpha, and without it the placeholder keeps the platform's colour (LLP 1104
D3; `contract vocab ::placeholder`):

```contract
style Field
  ::placeholder
    color="#6b7280"

component App
  state dark = false
  view
    column
      input placeholder="Search" class=Field
      textarea placeholder="Notes"
        ::placeholder
          color=(dark ? "#9ca3af" : "#6b7280")
```

A pressed, hovered, focused, disabled or checked look of your own is a state
part (LLP 1121 D8): a block of that state's paint rows, in a `style` or under
the node before its children.

```contract
style PostButton
  background-color = "#1083fe"
  :active
    background-color = "#0b5fbd"
  :disabled
    background-color = "#9cc8fb"

component App
  state busy = false
  view
    column class=PostButton press=post disabled=busy
      text "Post"
  action post
    busy = true
```

`:disabled` and `:checked` (`checked`, or `aria-checked`, `aria-selected` or
`aria-pressed` true or `some(true)`) are the runner's: they take `background-color`, `color`,
`border-color`, `opacity`, `box-shadow`, `-exact-tint-color`, and
`text-decoration` (and its longhands `-line`, `-style`, `-color`, `-thickness`),
`:checked` under `:disabled`, and `:disabled` is your own disabled look (no
default dim).
`:active` is the host's own press of the innermost node with a `press` or a link's
`href` (`link href=` or `button href=`). It takes `background-color`, `color`,
absolute `opacity`, `translate`, `-exact-press-scale` and the `transition`
shorthand (LLP 1061 D7). On a custom node the authored paint replaces the host's
default press and moves under Reduce Motion too. Native buttons keep their own
feedback beneath the authored paint.

On every host, the `:active` list times the press going in, falling back to
the node's list when `:active` leaves it unwritten. The node's list times the
release, and a release partway in reverses from what shows, shortened as CSS
shortens a reversed transition. A property left out of the selected list lands
at once. If only `:active` writes a list, the release uses the host's platform
timing: 120 ms on the web, iOS and macOS, GTK's button timing on Linux, WinUI's
on Windows and Compose's default spring on Android. Write `transition="none"` on
the node for an immediate release. Native buttons' authored colours land at once
in both directions, as do those of an iOS list row whose press is its cell's
highlight. With neither list written, custom nodes use that platform timing and
native buttons' authored overrides land at once.

The `translate` of `:active`
is an offset added to the node’s own translation: `translate="4px 4px"` moves a button onto an offset shadow
plate. It takes x and optional y as `translate` does: px, `rem`, a viewport
unit (`vw`, `dvh`, …), percentages of the current border box, or a `calc()`
of px, `rem` and percentages or of one viewport unit and percentages
(`translate="5vw calc(10dvh + 25%)"`); `rem` follows the root font size and
viewport units the viewport. A `calc()` that mixes a viewport unit with px,
`rem` or another viewport unit is refused, as are container units. A third
value is refused: a press is a 2D offset; use transitions for 3D motion.
Layout stays unchanged. On the web the hit area moves with the paint, as CSS
does, and the browser’s click rules apply. Native hosts keep the unpressed
hit area and use their press timing. Release or cancellation removes the offset.
Its targets may compute during ordinary commits, including a conditional class
and `none` to clear a target. Pressing needs no runner round trip.
Absolute active opacity and `-exact-press-opacity` are mutually exclusive
(`lower-state-press-paint`), as are two declarations of the press scale. Border
and shadow targets remain unsupported until their host paint is implemented.
`:hover` and `:focus-visible` take `background-color`, `color`,
`border-color`, `opacity`, `box-shadow`, and `text-decoration` (`-line`,
`-style`, `-color`, `-thickness`), shown at once while they hold (a
`:hover` replaces the platform's hover wash, as `:active` its press; on
the web a `transition` of the node's own on one of those rows still times it), the
focus's over the hover's, under the press. `:focus-visible` also takes
`outline` (`<width> solid <color>` or `none`) and `outline-offset` to restyle
or suppress the focus ring without losing native focus tracking (leaving them
unset keeps the platform's focus ring; `outline` and `outline-offset` are
refused in `:hover`, `:active`, `:checked` and `:disabled` — use `border-color`
or `box-shadow` there). Each host applies them on its own
tracking, over the node's rows (rows a part doesn't name show the base, also a
base that changes while pressed); hover and focus rows are literals, tokens included. A
disabled node takes none. The web (both targets), Apple and painted hosts
(Linux, Windows, Android) all honour these rows (LLP 1121 stage 8 B). A look's
`color` and `text-decoration` reach the node's text (a descendant that writes
its own `color` keeps it), so `:hover text-decoration="underline"` on a link or
pressable underlines its words on every graphical host, and `:hover color="ink"`
recolours them on the web and Apple (under a `color-scheme` boundary too;
Linux's colour look paints the box alone, and the outlines and text lines below
it that read `currentcolor`). A terminal entry applies a focused node's
`:focus-visible` `text-decoration-line` (setting or clearing underline and
strike-through on its words). It refuses (`terminal-refused`) a solid
`:focus-visible` `outline` (`outline="none"` and `"unset"` compile) and a
`:focus-visible` `outline-offset`; anywhere else, the compiler refuses both on
every target. It also refuses a `text-decoration-style`, `-color` or
`-thickness`, and a `text-decoration` shorthand with a non-default style, colour
or thickness, bare or in a state part, unless a later declaration overrides it
or it sits in a class arm that can never apply.
Looks also take `scale`, which stands in for the node's own `scale` while
the look holds: like it, it never lays out, and a `-exact-press-scale`
multiplies onto it. It moves there and back on the node's own `transition` for
`scale`, as a `:hover` rule's value moves in a browser, on every host with a
pointer (the web, a Mac's, an iPad's, Linux and Windows); with none it snaps,
and on the web so does one under a `-exact-spring`. An icon button that grows
on hover:
`button scale=1 transition="scale 150ms ease"` with `:hover` `scale = 1.08`.
Native buttons and list rows accept
`:active`; their other states remain the platform's. Active properties keep a
button native, including with `appearance="auto"`. Each written property overrides
that field; unwritten fields keep the native highlighted state. Clearing a target
restores the current native configuration. UIKit and AppKit own native button
tracking, cancellation and accessibility. Native Apple controls add no fixed
press curve to authored properties. A projected bar item, tab segment, menu row or
confirmation action accepts only properties its native API can express. The
host rejects an unsupported combination in the journal and keeps the native
component. A UIKit title-only bar item supports active `color`; image bar items
and per-item segments do not. Remove the unsupported properties.
A `select` that is not a list's row accepts `:hover` and `:focus-visible`, so a
form's text inputs and selects can share one field style. Hosts that draw the
field box (the web, and the neutral painted look on Linux and Windows) paint
those looks on it. That box is the web sheet's (a `1px solid` line, the
control's corners, the field's ground) under what you write, longhand by
longhand: a border width, style or colour, a corner radius or a background
you write replaces the sheet's, and `none` or `0` removes the line. Hosts that
present a platform select (AppKit `NSPopUpButton`, UIKit's pop-up `UIButton`,
Material's select) keep it untouched, drop the looks, and journal that once per
node. Where one of a field's looks colours its border, Linux and Windows draw
its focus ring outside the border, where the web draws its outline;
`outline="none"` removes it. A control whose `appearance` is a literal `"none"`
at every width (its own, or that of the `@media` block that wins there) is an
author-styled box and accepts all state parts. Other native controls refuse
state parts (`lower-state-target`). A list's row keeps its non-press states for
its cell whatever it is: make a box the row and put the styled element inside
it.
A node's own part whose state it never writes (`:disabled` with no
`disabled`) is warned of (`lower-state-dead`). A component's state part is
warned of only when no use of the component can enter that state.

A native control takes `accent-color` and, a field, the design's `Field`,
`FieldText` and `placeholder` roles, where its host honours them: the
schema's control-role table says which, per host
(`docs/control-roles-measured.md`). For each target the app ships (not the
terminal, which draws no colour, nor tvOS or watchOS, which have no column), a
parameter you set that the host there does not honour is said once, one line
for each declaration that sets it, naming every host and control
(`forma-unreachable: accent-color on macOS switches: NSSwitch draws the
system accent (the first at line 12; LLP 1121 D9)`): the platform's look is
the answer there, or a control of your own (`appearance="none"`, or a styled
pressable for a disabled prominent button). It is information, not a
problem: `verify` and `test` say it as a note and do not count it. A field's
own `color`, `background-color` (or `background`) or `::placeholder color`
wins over the role, so it is not judged.

A style a native host does not draw as written is recorded on its row in the
schema (`hosts`), and `contract vocab <name>` prints it. A style with no such
line has no gap on record, which is not a measurement. For each target the
app ships, an undrawn style is named once by `style-undrawn`, with the
unsupported scope and a supported route where one exists. It is information,
as `forma-unreachable` is. tvOS reads iOS's entries; a host that draws a style
differently (`differs`) is said by `vocab` alone.

### SVG blending

For overprint with `mix-blend-mode="multiply"`, put the background and all
crossing shapes inside one `svg`. iOS and tvOS composite that SVG in Core
Graphics; Android rasterizes it with tiny-skia before sending the picture to
its reader. macOS keeps its public Core Animation layer blend, including the
backdrop outside the SVG. The other CSS blend modes are supported there too. Blending with
boxes or a different surface outside that SVG remains unsupported on iOS and
Android. Canvas 2D's `globalCompositeOperation = "multiply"` also draws on both:
draw the backdrop and foreground into the same canvas. It does not blend the
canvas with the page beneath it.

### Field appearance, focus and sizing

A background, border or radius makes it your own box, as in a browser;
`appearance="none"` says so explicitly. This is decided once after classes
and shorthands: a row on any conditional arm counts, even if its value is
`none` on another arm. `background-clip` and `background-attachment` do not
make it bare. `appearance="auto"` explicitly asks for the native field and
refuses background, border and radius rows, naming each longhand. Appearance
is a literal, resolved from the class then the field's own attribute; to
switch it, write `if` with two fields. Excluded input types and the Markdown
editor keep the bare text-input box or their existing specialised control.

A focused field shows the platform's ring: the OS's on a native field, Exact's
on a bare one (LLP 1104 D6). `outline="none"` (or `outline-style="none"`)
takes it off on every host, for a field whose focus you draw yourself, such as
a ring on the card around a composer. It does the same on any other element
that takes the focus (a `button`, a `link`, a native control, a `tabindex`
box), as CSS's does; tvOS keeps its focus effect, which is how a remote
moves. The card's `focusin` and `focusout`
handlers hear the field's focus on every host without making the card a Tab
stop. `focusout` also fires when focus moves between descendants and when the
focused node is removed; its `FocusEvent.within` is false only when focus left
the card, whether or not the next element has an `id` (a menu that closes as
focus leaves it tests `!e.within`). `stopPropagation()` ends Exact's dispatch
of that focus event to further ancestor handlers (on the web, the browser goes
on delivering the DOM event); autofocus delivers these events too, with IDs
read when focus moves.
An element with no visible focus fails WCAG 2.4.7. Tab still reaches it and its
accessibility is unchanged. On an element itself, only `none` is admitted; inside
`:focus-visible`, `outline` also accepts `<width> solid <color>` beside optional
`outline-offset` to restyle the focus ring (leaving them unset keeps the
platform's ring; tvOS keeps its focus effect).

`textarea rows=3` sets its preferred height in lines (default 2); explicit CSS
height and `field-sizing="content"` override it. `maxlength=80` on text inputs
and textareas limits user edits in UTF-16 units; authored `value` updates are
not truncated. It does not apply to `input type="number"`.

An `input` of type text (the default), search, tel, url, email or password shows,
measures and edits its bound `value` without U+000A and U+000D, as a browser does
([HTML's value sanitization algorithm](https://html.spec.whatwg.org/multipage/input.html#value-sanitization-algorithm)),
so `field-sizing="content"` keeps one line. A `textarea` keeps its line breaks, each CRLF or lone CR as one LF, and an `input type="number"` keeps its value as written.

`intersect=seen` observes geometric intersection with the nearest ancestor
scroll container (or viewport). `action seen(e: IntersectionObserverEntry)`
reads `e.isIntersecting` and `e.intersectionRatio`; authored arguments precede
the optional record. It fires once on mount, including offscreen, then on
enter/leave at threshold 0. The ratio is a snapshot, not a continuous progress
signal; edge contact may be true with ratio 0. `intersect-margin="200px"`
expands the root for overscan; a literal of one to four `px`/`%` lengths (units
are case-insensitive) has IntersectionObserver's `rootMargin` semantics (percentages use the corresponding
root dimension, as in Chrome).
On iOS, a `resizes-visual` route's viewport also counts as a root. `overflow: clip` remains
an intervening clip, and margins expand only the observer root.
Removing a node stops observation, with no synthetic leave. Both web targets
use the browser. AppKit, UIKit and Linux sample native layout and scrolling;
inline runs, moving presentation geometry, rotated roots and SVG clip references
remain unqualified (LLP 1005, intersection visibility; LLP 1001 records the
percentage-margin spec deviation). Other native hosts remain unqualified.
Container queries and live-position feedback are still deferred.

`resize` is CSS's: `vertical` (or `block`), `horizontal` (`inline`) and `both`
give a textarea the grip a person drags to size it, on the web and on the Mac
and iOS. Only a textarea has a grip on a native host, and no native host other
than the Mac and iOS draws one. The drag writes `width` and `height` as the
browser's inline style does, inside `min-*` and `max-*`. Tailwind's preflight says `textarea { resize: vertical }`;
here a textarea's default is `none`. Given an action instead,
`resize=fit` is the element resize event, `ResizeObserver`'s: `fit` hears the
content box's width and height after the first layout and whenever they change
(one more parameter: its `DOMRectReadOnly`), on every host
([Events](contract-grammar.md#events)); read other boxes there with `frame(id)`
rather than polling with a timer. `user-select="none"` prevents
ordinary text selection; `auto` is the default, and on the Mac it is AppKit's:
a label inside a button, link or other control, or in a `header`, `nav`,
`footer`, toolbar, tablist or menu, is not selectable, while an `article`'s text
and other content text is (so put prose a reader copies in `article`, not a
`header`). On iOS `auto` is UIKit's, where a label selects nothing: write
`user-select="text"` on prose a reader copies (on the text or a container above
it), and a long press or a double tap there selects a word with the system's
handles and its Copy, Select All, Look Up, Translate, Search Web and Share menu.
Putting `user-select="text"` on a container around multiple selectable `text`
paragraphs spans all of them with one shared selection (`SelectionDocument`),
provided there is more than one selectable paragraph, none of them has a
`contextmenu`, context popover or inline context menu, and no scroll container
or pressable sits between the touched paragraph and that container. A `user-select="all"` container spans all of its selectable paragraphs as one
atomic unit when none of them has a `contextmenu`, context popover or inline
context menu (even across a nested scroll container or pressable, per CSS UI 4
§6.1). A selectable paragraph inside a scroll container below a
`user-select="text"` container (such as a horizontally scrolling code box inside
a comment) joins the outer shared selection while a selection started outside
the scroll container is active, while a selection started inside the scroll
container stays within it. On both macOS and iOS, Copy joins separate selected `text` blocks with a
blank line (`\n\n`), so a code block whose lines should copy with single line
breaks belongs in one `text` with `white-space="pre"` (using inline runs for
highlighting). Tapping outside an active iOS selection clears it, and
`removeAllRanges()` clears it from Contract. A label inside a control stays
unselectable unless the
`text` is said on it or inside the control. On the web `auto` leaves the
choice to the page's stylesheet, but a control's label (a button, link,
pressable or control role) is not selectable there either; a text's own runs
select with it. `user-select="all"` makes an element's text one unit, as CSS
UI 4 has it (a path, a device code): on the web and macOS one click in it
selects all of it, and a drag, a Shift-click
or Shift with an arrow that reaches into it takes it whole. On iOS a long
press or a double tap in it selects it instead of a word, and a tap selects
nothing, as on a `UITextView`; an element around one or more paragraphs selects
all of its paragraphs together. An inline run that says
`all` is selectable in text that is not (a label, a `header`), alone, on
all three. Text that presses (`press=`) still presses on each click or
tap; on macOS it does not select, and on iOS a tap while it holds a
selection clears the selection, as in a text view. On Android a long press on
`user-select="text"` selects a word. The handles adjust the selection within
one paragraph, and the floating toolbar offers Copy, Share and Select all.
An inline or enclosing `all` selects its text as a unit. Dragging the paragraph
away from a handle scrolls its container. On Linux and Windows, drag across opted-in text,
double-click a word, or triple-click a paragraph. One click selects a run marked `all`.
Ctrl+C copies the visible text when the host supplies a clipboard.
On tvOS, `text` and `all` leave their content unselected. `contain` is refused by
name: no native host has it. These rows take literals
or choices of literals, so unsupported runtime values cannot bypass the check.

## Colours and type

**Colours: say a role, not a value.** Leave a colour unsaid where you can (text,
tint, page and sheet backgrounds, separators and controls are the platform's).
Where you must say one, name a role, which each host resolves to its own colour
for light, dark and Increased Contrast (`labelColor` on iOS, the browser's own on
the web; LLP 1095): CSS's system colours `Canvas`, `CanvasText`, `LinkText`,
`GrayText`, `AccentColor`, `AccentColorText`, `Field`, `FieldText`, `ButtonFace`,
`ButtonText`, `Highlight`, `HighlightText` (`AccentColor` and `LinkText` are the
tint: the nearest `accent-color` a node or an ancestor sets, else the platform's, as
UIKit's inherited `tintColor` is; `AccentColorText` is the ink on that accent, on the web
black or white by its lightness as a filled button's label), and Exact's `-exact-label`,
`-exact-secondary-label`, `-exact-tertiary-label`, `-exact-quaternary-label`,
`-exact-placeholder`, `-exact-separator`, `-exact-opaque-separator`, `-exact-link`,
`-exact-symbol` (what a symbol nobody tinted is, the initial `-exact-tint-color`:
the tint on iOS and the web, the secondary label colour on the Mac),
`-exact-background`, `-exact-secondary-background`, `-exact-tertiary-background`,
`-exact-grouped-background`, `-exact-secondary-grouped-background`,
`-exact-tertiary-grouped-background`, `-exact-fill` (and `secondary-`, `tertiary-`,
`quaternary-`), and the hues `-exact-system-red`, `-orange`, `-yellow`, `-green`,
`-mint`, `-teal`, `-cyan`, `-blue`, `-indigo`, `-purple`, `-pink`, `-brown`,
`-gray` (each `-exact-system-…`). `color="-exact-secondary-label"`, not
`color="#8e8e93"`; `border-color="-exact-separator"`, not a grey hex. Surfaces come
in pairs: a card on a plain page (`-exact-background`, or unsaid) is
`-exact-secondary-background`; on a `-exact-grouped-background` page it is
`-exact-secondary-grouped-background` (white in light mode on iOS and the web, so on a plain white page
it vanishes there; on the Mac both card roles are AppKit's under-page grey); a surface inside either card is its pair's tertiary role. A route whose
scroll is a grouped list (`list appearance="auto"`, `inset-grouped` or `grouped`) is a
`-exact-grouped-background` page with nothing written, bar to bottom edge, so a switcher
or summary between its `header` and the list sits on the list's grey (LLP 1116.007 D5); a
`background-color` on the route, or on that content, wins. One on the list itself is its
ground around the cards, which keep theirs: `transparent` shows what lies behind it, such
as an `aria-hidden` `svg` at `z-index=-1` (LLP 1084 §6.5). A brand colour
the platform has no role for is the one place for a literal. For custom Increased
Contrast variants on app tokens in `app.forma`, write `when contrast=more: <value>`
on the token (combinable with declared app axes such as `when dark-style=dim contrast=more:`;
`contrast` is a read-only host trait, so never declare it in `axes`, `setMode`, or `-exact-mode`).
On the web it lowers to `@media (prefers-contrast: more)` CSS custom properties; on native
hosts it follows the OS Increased Contrast preference automatically (LLP 1121 D5).

**Type: say a heading, not a size.** Body text is the platform's body size
already (the root font size: Dynamic Type's body on iOS, 13 on the Mac, the
browser's 16). A `text role="heading"` with no `font-size` or `font-weight` of
its own is the platform's text style for its `aria-level` (LLP 1115 D3): 1
`title1`, 2 (the default) `title2`, 3 `title3`, 4 and on `headline`. Apple's ramp
gives 28/22/20/17 pt at the iOS default, 22/17/15/13 pt on the Mac and
27/21/19/16 px at a 16 px web root. Android's Material look uses 28/24/22/16 sp
at a font scale of 1 (LLP 1115.001 D4). iOS, macOS and Material keep each style's
weight and leading. The web, neutral and terminal looks use bold for levels 1
and 2, semibold for 3. Omit heading sizes and weights unless customizing them.
An authored `font`, `font-size` or `font-weight` wins; an inherited one does not.

Native navigation bars and grouped-list headers own title spacing, and title
typography the author leaves unsaid. A `font-family`, `font-weight`, `font-style`
or `font-size` written on a bar's heading replaces that one part of the
platform's title font: on iOS in the navigation title (a level-1 heading's size
is the large title's, any other's the inline title's), on the Mac in a modal
route's sheet title. The Mac's window title keeps AppKit's font, which no public
API changes. A heading inside an iOS pressable title group takes the same
authored typography over the bar's headline font.
On an iOS route, set the inline and large title, text item and Back title fonts
through the header's `font-family` or through a Swift hatch, choosing one per route.
On iOS, a route's level-1 heading gives a large navigation title; other levels
give an inline title. Set UIKit's `largeTitleDisplayMode` through a native access
hatch to change presentation while keeping the semantic rank. Check the host's
implementation for its supported APIs.

Other text takes a style by name with `font`, as WebKit's
`font: -apple-system-headline`: `font="-exact-footnote"` (or
`"-apple-system-footnote"`) sets the style's size and a `normal` font style, and
the style's weight and leading as each platform draws it (LLP 1115.000 D12.2),
beating an inherited weight or line height as CSS's shorthand
resets them. The styles are `-exact-large-title`, `-exact-title1`, `-exact-title2`,
`-exact-title3`, `-exact-headline`, `-exact-body`, `-exact-callout`,
`-exact-subheadline`, `-exact-footnote`, `-exact-caption1`, `-exact-caption2`;
`font-size="-exact-caption1"` alone sets the size and keeps an inherited weight
and line height, the style filling only what nothing above says.
`font-size="min(-exact-subheadline, 31px)"` grows with the text size up to its
cap, whether written literally or bound to a string, as UIKit's
`UIFontMetrics.scaledFont(for:maximumPointSize:)` holds one: for a
row of equal cells that must stay one line at the accessibility sizes (a week's
day numbers, which UIKit's calendar caps at 31 points), never to shrink text. A weight or
line height written on the node wins either way, and `layout` names each one's
source (`style`, `heading`, `inherited`, `authored`). `font` takes nothing else
but `inherit`, the common reset's: a control's text then takes every font
longhand from the text around it.

On iOS a text style's line height is the pitch UIKit sets the style at for the
current Dynamic Type size, on every line, and it inherits as a multiple of the
font size. Text in a system font that says no size and no line height is body
and takes body's (22 pt at the default 17). A written size that is no text
style (`font-size=17`, `font-size="1rem"`) and a declared family keep `normal`,
the face's own metrics; so does text whose font a control or a bar gives.

Bold Text (iOS's setting, Android's font weight adjustment) weights the system
font one step heavier, a written weight included, as a hand-built app's text
is, and leaves a family the app names alone: write the weight you mean, not one
you expect the setting to add (LLP 1115.000 D12.3). A drive turns it on, on
Apple, with `prefer bold-text true`.

A colour is any CSS colour the browser paints: hex, `rgb()`, `hsl()`, `hwb()`,
a named colour, `transparent`, `lab()`/`oklch()`/`color()` (clipped to sRGB
natively), or `light-dark(a, b)`; the kernel parses it once for every host.
An app names its own colours once, in a root `theme` block, one
`name="colour"` line an entry: a colour, a role (`card="secondary-grouped-background"`)
or another entry's name. A row writes the name as any colour, in every colour
row and inside shadows and gradients (`color="brand"`,
`box-shadow="0 1px 2px brand"`), and a string from data naming it reads the same
colour. An entry named like a role (`-exact-secondary-label`, or LLP 1095 D4's
bare `secondary-label`, or `Canvas`) overrides that role where a row names it.
Cycles, and a name inside `light-dark()`, are refused (LLP 1095 D4).

For an older design file, rename it to `app.forma`, change its header to
`forma <name>` and rename the manifest's design key to `forma` if present.
The old CLI verb refuses with the command to use: `bun exact.mjs forma`.

An app with a brand, or modes the person picks, writes its design in
`app.forma` beside `app.contract` (or the file `app.json`'s `"forma"` names)
instead (LLP 1121): a `theme` block of tokens (`surface.card =
light-dark(#f1f3f5, #16181c)`, written as CSS, dotted names allowed), and an
`axes` block of app modes (`dark-style = black | dim  under scheme=dark`), each
token's value in a mode on its own `when dark-style=dim: …` line. Rows name a
token as they name a role, and an expression over tokens
(`color-mix(in oklab, accent.fill 40%, surface.card)`) is folded by the build,
written whole, in a choice's arm or inside a shadow; a mix of colours alone
(`color-mix(in srgb, red 35%, transparent)`) is a token in the `theme` block.
A `color-mix()` built at run time (`` `color-mix(in srgb, ${tint} 9%, surface)` ``)
is made where its row is set. Off the web the function the build folds one with
makes it, so it is the colour the same mix written in the source is; on the web
the browser makes it. Its operands are colours, `light-dark()` pairs, other
mixes and colour tokens; a token is read in the node's mode, each side of its
pair is mixed apart, and the row follows a `setMode` or a token edit. A
`light-dark()` half names no token. Off the web, a platform colour as an operand
(a role the design does not override, or one drawn in the accent (`AccentColor`,
`LinkText`, `-exact-link`), which follows an authored `accent-color`, a token
that stands for one, `-exact-platform-color()`) is refused and the log line says
why, since a mix
made once could not follow the platform's changes to it. So are `currentcolor`,
a `none` component, a relative colour (`rgb(from …)`), `contrast-color()` and a
`calc()` percentage, with the usual `invalid … value` line and no build warning,
as the value is built at run time; the build folds the last three in a mix
written in the source. The browser mixes all of them.
`setMode("dark-style", "dim")` sets the window's mode; `-exact-mode="dark-style=black"`
on a node holds its subtree in one (pins are `axis=value`, by spaces or commas;
`axis:value` is refused), and inherited text inside takes the pin's value. The
agent's `prefer mode dark-style=dim` sets it from a drive (the app's own
`setMode` still wins after it: an app that restores a kept mode at launch
overrides an earlier `prefer`, so prefer after `clock data`; a dev reload keeps
the window's mode unless the edit removed it), `layout <id>` shows
the token beside each row's value, and `bun exact.mjs forma check | eval --mode
… | ir | fmt` checks the design, prints its tokens in a mode, writes its IR, or
puts it in its one layout (`fmt --check` changes nothing). The
rule: a role if the platform has one, a token if it is the brand. A token one
colour in every scheme by design (white ink on a brand fill, a black ground
under media) says so with `scheme=fixed` after its value (`white_100 = #ffffff
scheme=fixed`), and `lower-colour-one-scheme` leaves it alone; an unmarked one
is reported once, at its line in the design. `pair=surface.page` after a
foreground's value names what it is drawn on (a token or a role);
`contract forma check` warns when the two fall below 4.5:1 (`forma-contrast`).
The brand's states come from the theme, not a hatch (LLP 1129): `AccentColor =
accent` is the app's tint, so the keyboard's focus ring is drawn in it (on the web
a solid 2 px line, which reads on a control filled with the accent); `Highlight`
and `HighlightText` colour selected text on the web (iOS draws it in the tint); a
`button` you fill (`background-color="accent"`) hovers in its own ink, as the
filled button does, and a row or card of your own (a `link` or a pressable)
hovers in the brand's colour by a `:hover` part; a sheet's corners are
`border-radius` on its route. A button
in the brand's shape is a face you write on a `button` with no `buttonStyle`; a
`buttonStyle` is the platform's control, which takes the accent and no radius
(`lower-button-style`), and `ButtonText` and `LinkText` are the tint's, not the
theme's (`lower-theme-tint`).
A type token is CSS `font` syntax (`type.body = -exact-body/1.35 "InterVariable"`):
`font="type.body"` writes only the longhands it names, so the text style's own
weight applies where it names none. Its size (and line height) may also be a CSS
math expression (`calc()`, `min()`, `max()`, `clamp()`) over `px` and `rem` (such
as `max(23px, 1.3529rem)/1.2174 "Inter"` for a pixel floor that still grows with
Dynamic Type and browser text size) or `min(<text style>, <px>)`; a constant `px`
size is warned of (`forma-type-fixed`: it does not follow the person's text size).
A family token
is a stack (`family.text = "InterVariable", system-ui`), named by `font-family`.
The checker validates family stacks in both token kinds even when no row reads
them. Unsupported generics such as `cursive` are refused at the token's value.
One that varies by a mode goes on the text, not its container
(`forma-inherited-axis`); on the JS target each row it writes is a property
per mode (`--x-type-body-size`).
A component declares what a designer may tweak in a `params` section (LLP 1121
D15), one param a line: `radius: length = "radius.md"  range="0..40"  step=1
control="slider"  group="Shape"  priority=1  label="Corner radius"`. A param is a
token the component owns: its default is any token value (a literal, a token, or
an expression over tokens and the component's other params), and its rows and
defaults name it `param.radius`; a generated internal token name is refused
(`forma-param-unknown`). Every instance shares it. Its full name is the
component's declaring file and name, `post.contract#PostButton.radius` (an import
alias never changes it; moving the file makes it a new param), and
`PostButton.radius` where no other component has that name (a package's file
is its package's however a `use` reaches it). A param is a row's value in its
component's own rows (a style, shorthand or motion row, an image's `symbol:`
source): a string or a template, through `?:` branches, `match` arms and `+`,
as a motion token is; and its defaults. Passed in a component's argument, it is
the child's row's value. One in a `style` that one component's view alone
applies is that component's (LLP 1139 D3); one in a `style` another
component applies too, a `keyframes` or a state's value,
or in what a row computes (a function's argument, a condition, a comparison,
a callback), or that a child reads otherwise than as a row's value, is refused
(`forma-param-scope`). A param no
row of its component reads (a state part's row counts: `:active`'s
`background-color = "param.pressed"`), directly or through another param, is refused
(`forma-param-unused`); a ranged length is px (`forma-range-unit`), or a base
name or an expression over one, checked in every platform's column, and its
default must be inside the range in every mode; `control` follows the kind
(`color`, `slider`, `stepper`, `token`, `select` with `options="a|b"`, `none`),
and `priority` is 1 to 3. A design token may not be named `param.…`.
`contract forma ir` and the design server's `describe` list them under
`components`; `contract forma check` builds an app with params to admit its
design (a dial only a param reads is read), counts them apart, and charges a
refusal or warning on one to its default. A view that isn't Contract (a native module's, a Rust canvas
component) declares its params in the design instead: `component MapCard`, then
an indented `params` block of lines like a dial's, any kind (`inset: length =
8px  in 0..24  control=slider  priority=2`). Its identity is the design file
and the name (`app.forma#MapCard`); its declaration keeps every param, and
what its default reads, as the code reads them by name; a `when` is not the
component's (the app's design sets a param per mode).
The app sets a param's value in its
design's `params` block (`PostButton.radius = 8px`, `when` lines too), which
every instance shares; the design server's `set-param` writes it,
`unset-param` takes it back to the component's default, and a line naming no
param of the app is warned of.
A package can ship a design (LLP 1121 D11): a file named for the last part of
its `package.json` name (`@exact/reading` → `reading.forma`) beside its entry
file (what `exports` maps `.` to, else `index.contract`), or the file its
`package.json` `"forma"` names inside the package. It starts `forma reading`
and holds one `theme` block of tokens named `reading.…`, which the package's
views name. An app that uses the package gets them. The app's design sets one
by its full name (`reading.card = #abcdef` in `app.forma`), which replaces the
package's, `when` lines and all. A package's design may declare its
components' params (`component Map` with `params`, named
`<package>/<file>#Map`, as its Contract components are), whose values the
app's design sets (`Map.pin = #000000` under `params`, or the full name). It
may declare icons (`icons`, `reading.star = icon(sf "star", svg "star.svg")`),
each named `reading.…` and naming only its own package's icons; the app's
design overrides one by full name under its `icons`, whole. An icon's SVG path
is relative to the `assets/` of the root whose file writes it: the app's
directory for the app's, the package's root for a package's (an icon's, or a
param default's `icon(svg …)` in its design or its Contract), so a package
whose `"forma"` is `theme/palette.forma` still reads `<package>/assets/`; in v1 it must be a one-colour template
(`forma-icon-svg`). It declares no axes, dials, `params` lines or `exports`
(`forma-package-block`; its `when` lines name the app's axes), declares only `reading.…` names and none of the
base names (`forma-package-name`), and a token in it names only tokens the
same file declares, roles, and the base names `space.xs`…`space.xl` and
`radius.sm`…`radius.full`, which the app's design defines until the base scale
ships (`forma-unknown-token`). An app can't use two packages whose names end
alike (`@acme/reading` and `@other/reading`) when both ship a design. A
refusal points at its line in the package's file. `contract forma
check|eval|ir|gen` and the design server fold the app's design with its
packages' tokens, as the build does.
A length token may name a base name bare (`card.pad: length = space.md`) or in
a `calc()`, `min()`, `max()` or `clamp()` with px and numbers
(`calc(space.md * 2 + 4px)`): each host reads it in its own column, and the
compiler checks every column, naming the one a row refuses (a padding that is
negative on mac). A shadow token's lengths may be any of these
(`card.shadow: box-shadow = 0 space.md calc(space.sm * 2) black`), checked in
every column the same way (a blur negative on mac is refused); a literal
`box-shadow` row's lengths stay px, so name a shadow token there. A base name
times a length, and `rem`, `em` or `%` beside one, are refused.
A row's own value may be a `calc()`, `min()`, `max()` or `clamp()` over length
tokens (`margin-top="calc(var(--space-2) * -1)"`, or `calc(space-2 * -1)`):
each token is read where the row is drawn, so a `rem` token stays `rem` and
one that varies by mode follows it. A value computed from state or data
names a token only whole. When an ordinary length or colour row written directly
as a whole string literal names an unknown dotted Forma token
(`width="space.missing"`, `background-color="surface.muted"`), Contract reports
`forma-unknown-token` at that literal. An unknown undotted Forma colour name
(`color="brnad"`) gets `forma-unknown-token` only when a non-empty theme table
is bound (for example from `app.forma`, an inline `theme`, a linked package
design, or a theme-bound component param such as `color` or `length`; a
`duration`- or `easing`-only param binds no table, leaving undotted colour typos
as `lower-attr-value`); when the app supplied neither `app.forma` nor an inline
`theme`, that `forma-unknown-token` is reworded to name the missing app design.
When building `app.contract` with no design, the diagnostic directs you to
`app.forma`'s `theme` block; when building any other entry that loaded no app
design, it states that no app design was loaded for this entry. Malformed
values, rows rewritten from `var(...)`, substituted component arguments,
specific authoring refusals, state-part rows, pre-fold declared names and names
under a loaded library or unparsed package namespace keep their own diagnostics.
A component's argument may hold a token among other words
(`Card(shadow="0 1px 3px var(--ink)")`, where `Card` writes
`box-shadow=shadow`): the row reads it as the same value written in the row,
and a text that shows `shadow` shows it as written. A `state`, a `derive` or a
`fn`'s result that a style row reads carries its `var()`s the same way
(`state shadow = "0 1px 3px var(--ink)"`, and an action's assignment to it).
When a `derive` or `fn` holding a `var()` among other words is also read
outside a style value (for example in text, a comparison, a condition, or a
non-style attribute or argument), those reads keep the value as written. A
`state` also read outside a style value is not carried: its row gets the
`var()` as written, and the build does not check the name.
A package that is `"private": true` and ships a design is a library (LLP
1139): each component its entry declares or re-exports is held to its rules.
Its spacing, corner and colour rows (a shorthand's each side; `border`'s
colour), and its params' defaults of every kind, name a param, a token, a
role or a base name, or compute over one (`color-mix`, `light-dark`,
`calc`), never a literal (`0`/`0px` and CSS keywords such as `auto` and
`transparent` excepted; `lower-library-literal`); a control's role is the native control's (`input`,
`textarea`, `select`, `progress`, a native `button`) with what its platform
needs (`checked` and a non-blank `aria-label` or `aria-labelledby`, a
range's `min`/`max`, …;
`lower-library-control`); each of its buttons (a `button`, or a node of
`role="button"`) is named, by a non-blank `aria-label` or `aria-labelledby`
or a text of its own, and one whose look reads a state (a bool prop or inject named
`selected`, `current`, `pressed`, `checked`, `on`, `active` or `expanded`, in a `?:`,
`match` or class) says it aloud through `aria-selected`, `aria-pressed`,
`aria-current`, `aria-checked` or `aria-expanded`, or a label that reads it
(also `lower-library-control`; any other bool, a size or an ink, is
presentation); and nothing in the package reads the host it runs
on (`exactDelivery`, `exactSurface`, `exactViewport().displayMode` read
from the viewport wherever the package passes it: an alias, a `provide` or
`slot` line, a `fn`, an injected action a part calls with it, and a line
that reaches a part through another library package's component; a fill
that is never rendered reads nothing; a prop's `displayMode` is the app's
data; `lower-library-platform`). Not checked yet: an injected value whose
provider is outside the package, and per-platform host entries (no syntax
for them). A field names its active option with `aria-activedescendant`
([combobox recipe](recipes/combobox.md)); it is read only by the web today. Its names are its API: an app line or a Contract row naming a
name under its namespace that it doesn't define, or a param line naming one
it lacks, fails the build (`forma-package-unknown`; the nine base names are
no package's), and its params are named in full, a short name that names
none too (`forma-param-short-library`). The in-repo `@exact/actions`'
`BarItem` and `HeaderButton` are for an app's own authored bar and header (a
design's, as Bluesky's are); the platform's `tabs` and `header` routes stay
the platform's, and no library component wraps them. A `BarItem` says its
selection as the bar's current item (`aria-current="page"`, iOS's selected
trait) and takes no long press itself: an item held for more puts
`contextmenu` on its slot fill (Bluesky's Profile avatar), so the press lands
on the fill rather than the whole column.
`@exact/actions` also exports `FollowButton` `(id, following, text, label,
tone, size, shape, icon, press)`, a person's Follow button (Bluesky's
FollowButtonInner), an authored pressable under D9's exception as
`PostButton` is. Its variants are Bluesky's own: `tone` `"primary"`,
`"inverted"`, `"subtle"` or `"overlay"`; `size` `"small"` or `"tiny"`;
`shape` `"pill"` or `"round"` (icon only); `icon` `"both"` (plus, then a
check once following), `"follow"`, `"following"` or `"none"`. Its words are
yours: `text` is the visible label (Follow, Follow back, Following) and
`label` the spoken one (`""` speaks `text`). It says following by its label
alone, with no `aria-pressed`, so swap both with the state; a round one shows
no text, so give it a `label` in both states (`"Follow Ada"`, `"Following
Ada"`), which the compiler can't check. Each tone's fill and text, not
following and following, are params (`fill`, `ink`, `followingFill`, …,
`overlayFollowingInk`) over `actions.follow-*` tokens, its sizes are tokens,
and its press scales are params, one for a small pill, a tiny one and a
round one.
The in-repo `@exact/cards` exports PostCard, AtCard, ProfileHeader (and its
ProfileAlert shape), Avatar `(src, size)`, VerifiedBadge `(badge, size, ink,
mark)` and PersonRow; `badge` is `enum<"none", "verified", "verifier">` (as
ProfileHeader's and PostCard's), `"none"` drawing nothing. It was a string
with `""` for none until stage 15 B batch 2: pass `"none"` now, and a data
value of that enum type. `PersonRow` `(id, label, avatar, name, handle,
badge, pill, description, descriptionLines, divider, disabled, press)` is a
person in a list (Bluesky's ProfileCard), its one slot the trailing control
(a `FollowButton`, your own, or nothing). Its one press target is the link,
everything but the slot (`role="link"`, testId `<id>-link`, `label` its
spoken name, such as "View Ada's profile"); the slot is a column beside it at
the trailing edge, never in it, so the trailing control stays its own to a
screen reader, and the pill and description run under the names;
`handle` is the second line as shown (`"@ada.bsky.social"`), `pill` the
pill's text (`""` for none), `divider` `"bottom"`, `"top"` or `"none"`;
`disabled` dims the link (not your trailing control) and says so on it (`aria-disabled`) but doesn't stop `press`, so check in your
action. Avatar's and VerifiedBadge's `size`, and VerifiedBadge's
`ink` and `mark`, have no defaults: pass token or role names
(`size="cards.avatar"`, `ink="cards.badge"`, `mark="cards.badge-mark"`, or
your own), not literal colours, so setting those tokens restyles them.
`@exact/cards` also exports EmptyState `(id, icon, iconSize, tone, title,
message, button, buttonLabel, buttonIcon, buttonTone, press)`, what a list
shows with nothing in it: every text is yours, and an empty `icon`, `title`
or `button` leaves that piece out (`icon` and `buttonIcon` are image sources,
a `symbol:` name or an icon token). The three enums are required, with no
defaults: `iconSize` `"medium"` (48 points, Bluesky's usual), `"small"` (32)
or `"large"` (64) in a 64-point box; `tone` `"high"` (the message in the
label colour), `"medium"` (secondary) or `"label"` (message and icon in the
label colour); `buttonTone` `"primary"` (the brand blue) or `"secondary"`.
`@exact/lists` exports MenuItem `(id, label, icon, destructive,
first, pick)` and MenuGroup (a slot of items): a menu's drawn items in a
sheet, as Bluesky's menu is, not the platform's list cells; the sheet holding
the groups is yours and carries `role="menu"` (the items are `menuitem`s, the
group adds no role). Pass `first=true` on a group's first item, which has no
hairline above it.
The in-repo packages' icons are icon tokens, which an app overrides by full
name: `@exact/cards`' `cards.repost`, `cards.pin`, `cards.corner-down-right`
(PostCard's context and reply lines), `cards.ban`, `cards.eye-slash`,
`cards.warning`, `cards.circle-info` (ProfileHeader's alerts), `cards.attie`
(AtCard's visit button) and `cards.verified`, `cards.verified-check`,
`cards.verifier`, `cards.verifier-check` (VerifiedBadge), and `@exact/actions`'
`actions.reply`, `actions.repost`, `actions.heart`, `actions.heart-filled`,
`actions.bookmark`, `actions.bookmark-filled`, `actions.share`, `actions.dots`
(ActionRow), `actions.gallery`, `actions.camera`, `actions.gif`
(ComposeFrame's toolbar) and `actions.follow-add`, `actions.follow-check`
(FollowButton). Each but FollowButton's two has no `sf`, so Apple draws the
same path as the web; those two name SF Symbols' `plus` and `checkmark`
beside Bluesky's paths, so Apple draws the symbols (as some of the clone's
copies did; a copy that drew a path there changes, a named pixel change). The Attie mark, the toolbar's three and the badges' paths were inline
`svg` with `fill-rule="evenodd"`; each one's holes wind against its outline, so
it fills the same nonzero, and its SVG has no `fill-rule` (an even-odd icon
gives its app a new compat id). A badge is two one-colour templates stacked,
its ground in its `ink` and its check in its `mark`, so both colours stay a
card's tokens and a header's params; an override replaces one layer, its colour
unchanged. Still paths: `BarItem`'s and `HeaderButton`'s icons, which are their
caller's `d` (a prop), not the package's.
Code outside a view names a token by its name too (LLP 1121 D12): a data module
returns a `ColorToken` (or a `LengthToken`, `TypeToken`, … of its kind:
`contract types` declares the design's, so an unknown one fails `tsc`), and `bun exact.mjs forma gen ts|rust|swift|kotlin .` writes bindings into
`.exact/forma/` (never committed): `forma.ts` and `forma.css` (each token's
CSS per mode), `forma.rs` (`pub const SURFACE_CARD: Token<Color>`, and
`Token<Length>`, `Token<Number>`, `Token<Type>` for those kinds, which
`session.forma().get(SURFACE_CARD, place)` resolves in a running session), or
`forma.swift` (`ExactFormaToken.surfaceCard`, for a native view's
`ExactForma(view).color(.surfaceCard)`, `.length(_:)`, `.number(_:)` and
`.font(_:fallback:)`, a font at the person's text size with Bold Text's step),
or `FormaTokens.kt` (`FormaColor.SURFACE_CARD`, `FormaLength`,
`FormaNumber`, for `ExactForma(view).color(…)` in the app's hatches). A
component's param is named by `<Component>.<param>` there (`mapCardInset`,
`MAP_CARD_INSET`); two names that map alike are refused, naming both. The Apple
build writes `forma.swift` and the Android reader's `FormaTokens.kt` before
an app's modules compile.
Recipe:
[a brand](recipes/forma.md).
`color-scheme="dark"` (or `"light"`) on a node makes that subtree resolve
`light-dark()`, platform colours and glass in that scheme, as a sheet that is
always dark does; leave it off to follow the surrounding scheme (LLP 1034 §8).
A Theme setting calls `setScheme("light" | "dark" | "system")` in its action; the
choice is kept across launches and shown from the first frame, and `"system"`
forgets it.
An app that is always one scheme says `"userInterfaceStyle": "light"` or `"dark"` in
`app.json` (`automatic`, the default, follows the device). It is the app's appearance from
launch, as the device's would be: the launch screen, the first frame, sheets, alerts and the
keyboard are in it, `prefers-color-scheme` reads it, `setScheme("system")` returns to it, and
a drive's `prefer prefers-color-scheme` leaves it. A node's `color-scheme` still wins in its
subtree. iOS and tvOS write `UIUserInterfaceStyle`; macOS sets the application's appearance
before its first window; the web page declares it in its `color-scheme` and `<meta
name="color-scheme">` before the first paint. Android, Linux and Windows follow the device.
`status-bar-style="light-content"` (light text, for a dark surface),
`"dark-content"` or `"auto"` on any node, bound to state, sets an iOS or Android phone's
status bar: of what the bar sits over, the declaration painted on top wins.
`auto` follows the winner's `color-scheme`, else the page's scheme; without a valid
declaration iOS follows the page's scheme. Android resolves `navigation-bar-style` for navigation icons in the same scope, independently.
Without an explicit icon style, each Android system bar follows its projected header’s or root tablist’s ink, then the page’s scheme (LLP 1105 D7).
The element’s `background-color` fills the bar through the system band. Its `color` supplies the title, Up arrow, action icons and unselected destinations, defaulting to black or white on an authored background and to the device roles otherwise. On Android, the root’s `accent-color` seeds Material’s tonal-spot colours for the indicator, selected symbol and label, and enabled, untinted text actions; the design’s `AccentColor` seeds the whole scheme in place of the device’s palette (LLP 1115.001 D4). With gesture navigation, Android can choose the
handle colour from what the page actually paints. Android's modal routes are
pages that cover the bar; native sheet detents and transition completion are not
available there (see `host/android/README.md`, Edge to edge). On iOS a flip shows in
its batch's frame after navigation settles, and `status-bar-animation="fade"` fades
it. Android ignores the animation; other hosts ignore both properties.
`system-bars-hidden=true` on any node, bound to state, hides an iOS phone's
status bar and auto-hides its home indicator (it fades after a few seconds
without a touch, and a swipe still goes home): a full-screen game or toy. It
resolves as `status-bar-style` does, apart from it: a `fullscreen` route's
declaration wins over the stack under it, a sheet at `medium` leaves the bars
to the screen behind, and `false` is a declaration too, so a descendant's
`false` shows the bars its ancestor hides. A change waits for a push or a
presentation to land. The status bar hides and shows at once unless the
winning declaration has `status-bar-animation="fade"` (when none wins any more,
the one that went); a style change still fades by its own winner's. On a phone with no notch or Dynamic Island the status bar's 20 pt
leave the safe area, so the content of a route moves up to the screen's top;
elsewhere the top inset stays, as the home indicator's does at the bottom, and
nothing moves: a route whose content must reach the screen's edges (the game's
canvas) takes `-exact-safe-area-ignore="container"` and places its controls with
`var(--exact-safe-area-inset-*)`. On Android it hides the
status and navigation bars (immersive mode): a swipe from the screen's edge
shows them over the page for a moment, and the safe area loses the bars'
insets (the display cutout's stay), so content laid out against it moves into
the space they left. It resolves by the same rule, with Android's modal routes
covering pages (`host/android/README.md`, Edge to edge), and changes with
committed state; `status-bar-animation` does not apply there: the system
animates its own bars. Other hosts ignore it.
`wakelock="screen"` on any node, bound to state (`wakelock=(playing ? "screen" :
"none")`), keeps the display awake while that node is displayed; a hidden or
unmounted one holds nothing (LLP 1125 D11; `state.wakelock` is `{held, by}`).
`orientationlock` on any node (`orientationlock=(tilt ? "current" : "none")`)
keeps the window to a Screen Orientation API lock type, or `current`, while
that node is displayed; a sheet's lock wins over what it covers and a
descendant's over its ancestor's. A type only narrows the manifest's
`orientation`, and a lock inside a `dialog` is refused (LLP 1133.029;
`contract vocab orientationlock`).
`currentcolor` takes the node's `color` on borders, `background-color`,
`-exact-tint-color`, `box-shadow` (a shadow with no colour takes it too), text stroke and SVG paint. `unset` clears any row, and `inherit`
an inherited one (`color`, fonts, `fill`…); `inherit` on a row CSS does not
inherit is refused. `order` places flex and grid items. An image's accessible
name is `alt` or `aria-label`; `enterkeyhint` labels a soft keyboard's enter
key on the web, iOS and Android; in a `textarea` that key is Enter, a new line
unless a `key` handler prevents it (on Android only where the hint names an action:
a textarea with no hint, or `enter`, breaks the line itself). A bare number on a length row is pixels (except
`line-height`, where it is CSS's multiple of the font size), and the row takes
CSS's spellings too (`font-size="14px"`, `letter-spacing="-0.5px"`,
`padding="1.5rem"`; `stroke-width="2px"` but no `rem` there), bound or literal
(``font-size=`${size}px` ``). A separator's thickness is `-exact-hairline`, which
aims at one device pixel (a third of a point at 3x, half at 2x, a pixel at 1x),
where `0.5` is one only at 2x:
`border-bottom="-exact-hairline solid -exact-separator"`, or `hr`, which is that
line as a top border with no margin of its own (space around it is the `gap` or
`margin` you write). On a test page in Safari on the iPhone Duo simulator (iOS
27.1 at 3x), a hairline top border drew no pixel on a box whose top edge was at a
half-point y (`docs/agent-pitfalls.md`, "A line drawn as a filled
box"), and `hr` is such a border, so where a line may fall there, put
`border-bottom` on the box that carries the separator, or replace a standalone
`hr` with the bottom-bordered box that entry describes. The bottom border kept the
line drawn in that case. Give the standalone replacement for `hr`
`role="separator"`, which `hr` carries. Between the rows of a `list` write neither: its children are rows, and
the separator there is the platform's (LLP 1115.000 D16). A row whose value is a number and no text
(`opacity`, `flex-grow`, `font-weight`, `column-count`,
`column-rule-width`) takes a number where it is computed: a string-typed
expression there is refused, since the native hosts read no text on it (the
literal keywords and `px` of `column-count` and `column-rule-width` compile to
their numbers). `z-index` takes an integer or `"auto"`, its initial value, including in
a conditional (`z-index=(lifted ? 2 : "auto")`). An applicable integer,
including zero, makes a stacking context; `auto` does not. Nonzero values
stay within their parent's paint turn on every host (LLP 1083.000 §3.1).
`max-width` and `max-height` take `none`, CSS's initial maximum, or `auto`, and the web writes
`none` for either. A number field's (`input type="number"`, written so)
`min`, `max` and `step` take numbers, as a range's do; its `value` is its text.
On the Mac, Up/Down and accessibility increment/decrement step the number even with
`appearance="textfield"`. Apple number fields filter typing and paste while keeping signs,
fractions, exponents and input-method composition; `inputmode` alone does not filter text.
On Linux and Windows, ArrowUp and ArrowDown step the field as `stepUp()` and `stepDown()`
do, and typed, pasted or driven text keeps only what Chrome's number editor takes. On
Android the field is the platform's number `EditText` instead.

## Importing a shadcn or Tailwind theme

Before importing a shadcn or Tailwind stylesheet or copying a component's
tokens, move any inline `theme` entries from `app.contract` to a `theme` block
under the design file's `forma app` header. The design file is the path named
by `app.json`'s `"forma"` key, defaulting to `app.forma`.
Write each as `name = value` with unquoted CSS. Use the `-exact-` spelling for
Exact role values, such as `card = -exact-secondary-grouped-background`, and
keep references to declared tokens as written. Remove the inline block to
avoid `forma-two-sources`.

`bun exact.mjs forma import css <file>` reads custom properties on `:root` or
`html` and dark overrides in `@media (prefers-color-scheme: dark)`. It refuses
`.dark` blocks and writes nothing when any declaration is refused. For shadcn's
`:root` and `.dark` blocks or Tailwind v4's `@theme` blocks, use the commands
below. If the app has neither a design file nor an inline theme, create the
design file with the single line `forma app` first. `forma serve` and
`forma tool` need the file at startup. The JavaScript web loop picks up the new
file at the same URL. If you add the file while the Wasm web loop is running,
as for a game, restart the loop or use `bun exact.mjs forma serve .` for the
import.

Pass the loopback URL printed by the server that owns the design. This can be
`bun exact.mjs web`, `bun exact.mjs forma serve .`, or an already-running
`bun exact.mjs forma tool .`. Start `bun exact.mjs forma serve .` if no server
owns the design. A second owner is refused by `.exact/forma.lock`.

```sh
bun exact.mjs forma import shadcn globals.css <server url> --app .
bun exact.mjs forma import tailwind theme.css <server url> --app .
```

Review the held proposal while the owning server is running (stopping it drops
the held proposal):

- If `bun exact.mjs forma tool .` already owns the design, review the proposal
  at the loopback `/__forma/tool/` URL that tool printed (default
  `http://127.0.0.1:7740/__forma/tool/`). Do not pass `--via`: it rejects the
  tool's own origin (exit 2).
- Only when `bun exact.mjs web` or `bun exact.mjs forma serve .` owns the
  design, connect the [design tool](recipes/forma.md) with `--via` and open the
  `/__forma/tool/` URL it prints (default
  `http://127.0.0.1:7740/__forma/tool/`):

```sh
bun exact.mjs forma tool . --via <server url>
```

Running `forma tool .` without `--via` while `web` or `forma serve` owns the
design fails on `.exact/forma.lock`. The server writes accepted changes to the
design file named by `app.json`'s `"forma"` key (defaulting to `app.forma`); add
follow-up edits such as `pair=` in that same file so `forma check` verifies
them. For shadcn Neutral it proposes 18 `shadcn.*` colours as `light-dark()`
pairs, five chart colours with one value each, and `shadcn.radius` and
`shadcn.radius.lg` as lengths. It reports derived radii that use `rem` in
`calc()` and offers five optional role overrides separately. Tailwind proposes
`tw.*` tokens from `@theme` and pairs colour values with dark overrides. A light
and dark pair follows the colour scheme automatically. Use app axes for
additional modes the app offers.

Use a role if the platform has one, a token if it is the brand (LLP 1115).
Decline role overrides to keep the platform palette. In particular, keep the
default Neutral `--primary` as a token and decline its `AccentColor` offer: when
a prominent button (`buttonStyle="filled"`, `"bordered-prominent"`,
`"prominent-glass"`, or `"prominent-clear-glass"`) uses the design's tint, the
build reports `forma-contrast` because its white label has 1.25:1 contrast in
dark mode, below 3:1 (plain buttons without a prominent `buttonStyle` do not
emit this warning). `--accent` is shadcn's hover ground, not `AccentColor`;
leave platform control hover unsaid and use `-exact-secondary-background` in
`:hover` on an app-drawn row. Reserve `AccentColor` for the app's tint and check
it against white in both schemes if you set it.

`contract vocab color` lists the platform roles. Omit a colour row wherever
the platform's default already fits.

| shadcn variable | Exact |
| --- | --- |
| `--background`, `--foreground` | Omit for the page and body text. Use `-exact-background` and `-exact-label` where explicit colours are needed. |
| `--card`, `--card-foreground` | Use `-exact-secondary-background` for a card on the default page and inherit the text colour. |
| `--popover`, `--popover-foreground` | Let the platform draw menus, popovers and sheets. |
| `--primary`, `--primary-foreground` | Use `shadcn.primary` and `shadcn.primary-foreground` on app-drawn faces. Set `pair=shadcn.primary` on the foreground token in the design file to check contrast. |
| `--secondary`, `--secondary-foreground` | Use `-exact-secondary-fill` and inherit the text colour. |
| `--muted`, `--muted-foreground` | Use `-exact-tertiary-fill` or `-exact-secondary-background` for the ground and `-exact-secondary-label` for the text. |
| `--accent`, `--accent-foreground` | Keep platform control hover styles. For an app-drawn row, use `-exact-secondary-background` in `:hover`. |
| `--destructive` | Use `-exact-system-red` where a destructive colour is needed. |
| `--border` | Use `-exact-separator`. |
| `--input`, `--ring` | Let platform fields draw their own borders and focus rings. Use `Field`, `FieldText` or `-exact-placeholder` if you need to name the field background, ink or placeholder colour. |
| `--radius` | Use `shadcn.radius` on app-drawn faces and cards. Omit it on controls with `buttonStyle`. |
| `--chart-1` through `--chart-5` | Use `shadcn.chart.s1` through `shadcn.chart.s5`. |
| `--sidebar-*` | Keep platform sidebar styling. Use tokens for a sidebar the app draws. |

### Autocomplete and passwords

`autocomplete` on an `input` or `textarea` is HTML's attribute, written as
HTML writes it (`autocomplete="username"`, `"section-login current-password"`,
`"shipping postal-code"`). The web sets it as written. iOS and macOS read its
last field name (a trailing `webauthn` aside) as the field's AutoFill content
type, over the one `type` implies (iOS: `password`, `email`): `username`,
`current-password`, `new-password`, `one-time-code`, `email`, `tel`, `url`,
`name`, `given-name`, `additional-name`, `family-name`, `honorific-prefix`,
`honorific-suffix`, `nickname`, `organization`, `organization-title`,
`street-address`, `address-line1`, `address-line2`, `address-level1`…`3`,
`postal-code`, `country-name`, `cc-name`, `cc-given-name`,
`cc-additional-name`, `cc-family-name`, `cc-number`, `cc-exp`, `cc-exp-month`,
`cc-exp-year`, `cc-csc`, `cc-type`, `bday`, `bday-day`, `bday-month` and
`bday-year`.
macOS 26 offers verification codes from Messages and Mail in every text field;
`app.json`'s `host.macos.oneTimeCodeAutofill: "marked"` keeps them to fields
marked `one-time-code`.
`off` clears the content type (the web's `autocomplete="off"`); `on` or a
list HTML's grammar refuses (the web's default) leaves `type`'s, and so does
a name the platform has no type for (`country`, `impp`, `sex`), which only the
web can act on.

On iOS, setting both `autocorrect="off"` and `spellcheck=false` hides the
QuickType suggestion bar above the software keyboard; `autocorrect="off"` alone
clears suggestions while leaving the empty strip. UIKit has no public API to
hide the QuickType bar while keeping autocorrection (`inlinePredictionType`
toggles only inline ghost completions inside the field). Setting
`writingsuggestions=false` (or `writingsuggestions="false"`, inherited from an
ancestor as in HTML) disables Writing Tools (`writingToolsBehavior = .none`)
and inline predictions (`inlinePredictionType = .no`) on iOS and macOS, while
leaving unsaid fields at the platform default.

An `input type="password"`'s value is never agent output, on any host: `tree`,
`layout <field>` and the `type` reply show `value="•••"` for any value that is
not empty, whatever its length (an `expect text` on the field reads `•••`), and
`tree --ax` marks the field `protected` where the host has one (the web's
accessibility tree still shows one bullet a character, as Chrome exposes it).
`state` shows `"•••"` for any string equal to a live password field's text, in
its slots, derives and answers alike; an `expect state` and a drive's `clock until
state` compare against the text and print it masked. What the app stores (its data
module, its store) is the app's own; an `app.test.contract` `type … append` into a
filled password field is refused.

### Loading regions

`aria-busy=(not ready)` marks a region as loading for assistive technology.
The launch ledger used by `modules/observe` waits for busy elements before
recording time to interactive. On Apple and the JavaScript web target, a
mounted busy element holds `clock settle`, including inside a closed `dialog`.
An indeterminate `progress` implies `aria-busy`. The settle reply names each
busy element by test ID or view ID. Use `layout <id>` to find its source line in
a development build. Use `clock +1` to run a task due a commit later while
settle is blocked.

### Border and flex shorthands

`border`, `border-top/right/bottom/left` take CSS width/style/color in any order,
resetting omitted components to medium/none/currentcolor. Widths are px/pt,
unitless zero, or thin/medium/thick (1/3/5 px); styles are none/hidden/solid/inset/dotted/dashed.
The web and native GUI hosts paint dotted and dashed while keeping their widths.
A terminal draws each side's line in box-drawing glyphs (dashed `┄┆`, dotted `┈┊`; `┅┇`
and `┉┋` when a drawn side is 5 px or wider, as `thick` is); its corners stay solid.
At 1×, AppKit and Linux dot and curved-join pixels have a bounded raster
difference from Chrome. UIKit uses AppKit's painter; its simulator parity is
still unmeasured (LLP 1001, border semantics).
Other CSS border styles are diagnosed as native painter gaps. `text-decoration`
takes CSS Text Decoration 3/4 components in any order: line (`none`, `underline`,
`line-through`, or both), style (`solid`, `double`, `dotted`, `dashed`, `wavy`),
colour (any CSS colour, `light-dark()`, role, or `currentcolor`), and thickness
(`auto`, `from-font`, a non-negative length, or a non-negative percentage of the
decorating box's `font-size`), resetting omitted parts to `none`, `solid`,
`currentcolor`, and `auto` without resetting `text-underline-offset`. The four
longhands (`text-decoration-line`, `text-decoration-style`, `text-decoration-color`,
`text-decoration-thickness`) and inherited `text-underline-offset` (`auto`, signed
length, or percentage of `font-size`) work on web, Apple, Linux, Windows, and
Android. On Apple, solid `auto`-thickness decorations with `auto` offset stay on
native CoreText attributes to preserve system skip-ink; other styles, thicknesses,
and underline offsets paint without skip-ink, as the painted host does (LLP 1001).
`box-decoration-break` takes `slice` (default, non-inherited) or `clone` on inline
`text` runs (CSS Fragmentation 3 §5.1, LLP 1093 §5): `clone` applies the inline
box's padding, border, and `border-radius` independently to every wrapped fragment
on web, Apple, Linux, Windows, and Android.

A flex shorthand's grow/shrink factors must be adjacent. `width`, `height`,
their minimums and maximums take `min-content`, `max-content` and
`fit-content`, and `flex-basis` (and `flex`'s basis: `flex="max-content"` is
`1 1 max-content`) takes those and `content`, laid out as Chrome lays them out
on every host (LLP 1001.001). `width="fit-content"` is as wide as the content,
up to the space the box has and no narrower than its longest word: a badge or a
card that hugs its text without a flex row around it. `max-content` is the
content on one line, `min-content` as narrow as its longest word, and
`max-width="max-content"` caps a stretched box at its content. A keyword height
is the content's height, but a flex or grid item with one no longer stretches.
`fit-content(<length>)` (Chrome takes it only in a grid track), `stretch`, the
`-webkit-` aliases and `calc-size()` are refused by name.

Font lists distinguish quoted local names from unquoted CSS generics. The eight
mapped generics are system-ui, ui-sans-serif, sans-serif, ui-serif, serif,
ui-monospace, monospace and ui-rounded. Other CSS generics and CSS-wide
font-family values are refused with the native mapping/stack representation
reason, rather than being silently treated as local family names.
CSS escapes and literal double quote characters at the start or end of a family
name are not implemented. Apostrophes and interior double quotes are supported
inside a name quoted with the other quote character.

On the web a list reaches the page as written, and the browser resolves it: each
family stays in its place, a one-word name bare (`Arial`, `BlinkMacSystemFont`)
and any other quoted. Only Safari knows the `ui-*` generics. A list that names
one and no CSS generic (`serif`, `sans-serif`, `monospace`, `system-ui`; in a
string from state or data also `cursive`, `fantasy`, `math`, `emoji`,
`fangsong`) ends with what its first `ui-*` generic means: `monospace` for
`ui-monospace`, `serif` for `ui-serif`, and `system-ui, sans-serif` for
`ui-sans-serif` and `ui-rounded`. So `ui-sans-serif, Inter, ui-rounded` is
served as `ui-sans-serif, Inter, ui-rounded, system-ui, sans-serif`, and a
browser that knows no `ui-*` generic tries Inter before the fallback.

An unquoted `-apple-system` is WebKit's name for the system face. It reaches the
web as written, literal or from state or data, and a browser that does not know
it tries the next family: `-apple-system, Arial, sans-serif` draws Arial in
Chrome on Windows. On a native host it is the system face, as `system-ui` is.
Quoted, it is a family's name, and no `font` declaration may take it.
