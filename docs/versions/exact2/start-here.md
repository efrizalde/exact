# Start here: building an app with Exact

The only required reading; the rest is lookup. A website reads [Start here: a website with Exact](start-here-site.md) instead.

## The idea

1. **Write the web, ship the platform.** Layout and names are CSS's and HTML's (flex, gap,
   `role`, `aria-*`). Say what a thing *is* (a `header` with a heading and
   buttons, a `tablist`, a `dialog role="alertdialog"`); each host draws its own control.
   A data table is HTML's `table` (`thead`, `tr`, `th scope="col"`, `td colspan=2`), terms and their descriptions a `dl` (`dt`, `dd`).
2. **Leave the rest unsaid:** controls, bars, type and dark mode are the platform's, and so
   are a `list`'s rows: its children are rows, so draw no separator and no press. So are the
   edges: measure no inset, keyboard, bar or device (`contract vocab edges`). A
   colour or size names a role (`-exact-secondary-label`, `font="-exact-footnote"`; `bun
   <exact2>/scripts/no-tells.mjs .` lists literals). Leave the accent unsaid: it is the
   platform's blue, and a filled button keeps its white label (a pale accent under
   it is warned, `forma-contrast`). A brand is an `app.forma`; a colour names a role or
   one of its tokens, `color="ink"` or `color="var(--ink)"` (`recipes/forma.md`). A card
   is `-exact-secondary-background` (`-exact-secondary-grouped-background` on a grouped page).
3. **Design your content:** a focal point (big type, a fill, a shape), a hierarchy in
   rows, an empty state with its next step in the list's place. A labelled entry or settings
   form is a grouped list (`grouped-form`), not cards of fields; a focal result (a timer, a
   converter's answer) stays a centred column (`max-width="26.25rem"`) or a `SummaryCard`.
   `use X from "exact:content"` draws them; the card gives each one's call (`none` for an option):
   - `RoundButton`: Start, Stop. `AnswerTile`: a choice; `status` is `"idle"`, `"selected"`,
     `"correct"`, `"wrong"`, `"dimmed"` or `"chosen"` (your pick once closed). `SummaryCard`: the one number, shown once
   - `RingProgress`, `StatBar`, `RowText`, `Badge` a status, `DoneMark` done or not; `EmptyState` with your `button` indented under it
4. **Compose as the platform does:** a row pushes its detail; create and edit are sheets; a
   phone gets one column, a wide window two (`responsive-columns`). Every screen, tab, detail
   and sheet is a route (`routes`, `push`, a row that is a `link href=path(…)`): on the web
   that is its URL, so Back, reload, a shared link and a new tab work, and focus moves to the
   new screen. A screen chosen by `if page == …` over a state has none of these, and the
   build warns (`lower-screen-by-state`). Tabs (a sidebar) need no code; a list beside its
   detail on a wide window is one attribute on the list's route, `navigationSplit="split"`,
   on a route positioned as the patterns place it (`position="absolute" inset=0`), which the web
   needs (in an iOS tab only an iPad splits, where the tab's first route asks). What a Back while narrow leaves when the
   split widens again is a choice (`contract vocab navigationSplitRestore`). The rows of a list the person deletes from swipe to
   delete and open a menu on a long press (`list-detail`, `contract vocab swipe`).
   `haptic("selection")` marks a choice in your own control, `haptic("success")` a task done.
   A chat's messages are bubbles in a transcript that opens at the newest and follows each
   new one, not a grouped list's rows (`chat-thread`).

## The workflow

```sh
bun <exact2>/scripts/exact.mjs new "$HOME/groceries" && cd "$HOME/groceries"
bun exact.mjs pattern      # lists the starters; `pattern <name>` writes one; source: docs/patterns/<name>/app.contract in Exact
bun exact.mjs ios --prebuild  # the first iOS build: ten to fifteen minutes, in the background; it names iOS in app.json
```

`new` also takes `--name Groceries --bundle-id com.yourcompany.groceries --with ios,android`. The folder's name is lowercase with hyphens, without a `-web`, `-apple`, `-linux` or `-gpu` suffix.
For an SDK-named folder such as `exact`, `--name Everbloom` supplies the crate prefix `everbloom`;
a prefix that still collides gains `-app`. The prefix stays in `package.json`'s `name` across
updates and directory renames. Authored host crates keep their own names.
`bun <exact2>/scripts/exact.mjs setup` takes a few minutes, a first macOS or iOS build ten to fifteen on a laptop, later builds a minute or two.
A machine without Rust can check a Contract and TypeScript app and build it for the web with matching prebuilt tools. From the app directory, `bun <exact2>/scripts/exact.mjs setup --platform web` installs what the web needs, and with `--check` reports it. Native builds and apps containing Rust need the Rust toolchain.
Before a platform's first build, `bun <exact2>/scripts/exact.mjs setup --check --platform ios` (or `macos`, `android`, …) names what it lacks, the Xcode it needs among them: `exact new`'s table shows the web's rows alone. On a booted iOS simulator, the check also reports accessibility settings that slow [app launches](recipes/porting-and-release.md). A build for a phone (`share`, `ios --device`) needs more than a simulator's: add `--device`.
Run each once and let it finish, in the background with a completion notification if your tool has one, rather than polling its log.

On Linux or Windows through WSL, install the [iOS cross tools](../README.md#building-for-ios-on-linux-and-wsl)
first. `ios` builds a simulator bundle without installing it; `ios --prebuild` does so
in the background. Running an iOS simulator, including `verify ios` and `agent ios`, needs macOS.

Start from the nearest pattern. The screen `exact new` writes, and its tests in
`app.test.contract`, are placeholders: replace both. `exact.mjs` runs from any
directory and selects its own app. A file operand is found where you are, else in
the app, and it says which it took. `pattern` prints its destination before writing;
an untouched starter is replaced, but an edited or manually emptied file needs
`--force`. To try another app, create it with `new <path>` and invoke that app's
`<path>/exact.mjs pattern <name>` (`pattern --help` shows an example).
Your shell commands have no such help, so keep one directory.

`test` discovers `*.test.contract` beside the app. To run a file in a subfolder,
use `bun exact.mjs test macos tests/board.test.contract`. It uses this app's program.
The standalone compiler, `contract test tests/board.test.contract`, looks for
`board.contract` beside the test, then `app.contract` beside it, then `app.contract`
beside the nearest enclosing `app.json`. Pass `--app <directory>` to select the app.

|`bun exact.mjs …`|What it does|
|---|---|
|`contract build app.contract --json --errors-only`|A CI gate: `[]` and exit zero mean no errors (omit `--errors-only` for every unaccepted lowering warning); it rewrites the types `app.ts` imports and type-checks it.|
|`verify`, `verify ios`|Builds, runs `app.test.contract` and each other `*.test.contract` beside it, `check`s the first screen and where each test ends (light, dark, two widths), reads each of those screens' accessibility tree once (`tree --ax`: a control with no name, or one a screen reader reaches though hidden or behind an open modal; counted as `check`'s findings are), relaunches once on real time, and reads those screens (on the web, also the ones the tests pass through) at the largest text size, where what spills is the app's layout to fix (the web comparison leaves out content iOS projects into its navigation and tab bars and, for apps that target iOS, its bottom toolbar; UIKit keeps those items at one size), with a remedy that keeps the text's size (no `line-clamp` in a list's row; `hyphens="auto"` only on a text of one word, which a UILabel breaks between syllables when it is longer than its line); `verify ios` also plays real touches on a long list on the first screen, once per build, and says `scrolling: like UIKit` or what a person would notice, each with UIKit's value and its cause, counting only what the app can fix: one report. A clean run on the app's platform is done.|
|`agent web --storage s1 "clock data" "tap add" "check both"`|Drives the app by hand, to see why something fails; `--keep-storage` reopens saved data.|
|`web`, `ios --run`, `android --run --url <url>`, `windows --run`|For a person watching: its URL, rebuilds on save; a simulator; an Android device following `web`'s live loop without rebuilding the APK on each edit; a window (from SSH, on the signed-in desktop). A second web loop of the same target for this app refuses, naming the first URL and PID.|
|`dev --ios`, `dev --android`, `dev --mac`|For you, looking at your changes in the native app: launches it once, then reloads each saved Contract or TypeScript change in place, keeping its state. On Android, use it rather than `android --run --url`, which is for a person following `web`'s loop. Rebuild with that platform's `--run` only when native code changed.|
|`share`|For a person to try an iPhone app on their own phone: prints an AppDrop link that installs it. Run it when the app is ready for them, and again after each change they should see; send the link it prints.|

An unanswered modal system alert gets one `verify` finding. The screen beneath it is left unjudged,
including at the largest text size; answer the alert before the test ends to check that screen.

`verify`, `test` and `agent` compile, build and serve their own copy, saying a compile error as `contract build` does: no `contract build` before them, no dev server. `test linux` and `agent linux` do not build: run `bun exact.mjs linux` first and after each edit; nor do `test android` and `agent android`, which drive the APK `bun exact.mjs android` builds and installs on the device `ANDROID_SERIAL` names (`verify android` builds it). Run `verify` when the features work; `verify ios` or `verify android` once at the end for a phone app. On Windows, `test windows`,
`agent windows` and `verify windows` build first and drive headless at `app.json`'s `host.windows.window` size, in
DejaVu Sans with no frame; `verify windows` also captures the app as it opens on the desktop (`windows-window.png`):
judge the look from that one. Windows uses ink by default, or CPU when the manifest declares `game`; `host.windows.painter: "ink"` or `"cpu"` selects either painter. `EXACT_PAINTER` overrides either choice. Headless drives explicitly use CPU unless overridden ([painter choices](reference.md#windows-painter)). A screenshot path with a space is quoted: `"screenshot 'C:\a b\x.png'"`. A screen you
want checked or captured is a test's end; a drive takes any others (`resize`, `prefer …`, `screenshot`).
To accept a lowering warning at one site, put `// exact-accept lower-symbol-alias` on the line
immediately above the reported line, using the warning’s ID. Separate multiple IDs with spaces.
Other sites still report that warning. A comment that accepts nothing (a misspelt ID, an ID with a
`:` after it, a blank line between it and the warning) is itself a warning, `lower-accept-unused`.
Text builds show the first 20 ranked warnings after acceptance.

Create seam types once with `bun exact.mjs contract types app.contract -o app.contract.d.ts`.
`contract build`, development web builds, and native development builds (`ios`,
`mac`, `linux`, `windows`, `android`, and `verify android`) refresh that declaration
when its source signatures change. `test` and `agent` build and refresh it on
`ios`, `mac` and `windows` without `--device`. On Linux and Android, `test` and
`agent` do not build; run a build after a Contract edit there. Native bakes with
`EXACT_UPDATE_TRUST=production` keep declarations in the build stage, except mixed
Rust/TypeScript apps with a composer (such as Fieldnotes), which also refresh the
editor copy before type-checking. `contract build` reports a refresh on stderr.
`contract types --check app.contract` checks freshness without writing.
Each working tree has a gitignored `.exact/checkout` link to its local Exact checkout
(a junction on Windows). First run `bun exact.mjs --help` to create it before opening
the guides or installing packages. Committed schema paths, guide links, package
`file:` dependencies, Snapback mounts and authored Cargo paths all pass through that
link, so they have the same meaning in main and linked worktrees.

The launcher uses `EXACT` first, then an existing link, then its recorded discovery
seed. A relative `EXACT` is resolved from the app directory, regardless of cwd.
A missing seed is also tried from the app's place in the main worktree, then beside
the app and repository. Ambiguous discovery asks for `EXACT=<checkout>`.
The seed is only a hint; build tools use the link's physical target.

`bun exact.mjs update` refreshes scaffold files and migrates every relative or absolute
`@exact/*` file dependency, override and resolution to `.exact/checkout`. It excludes
that link from authored Cargo workspaces. Run
`bun install` when it reports changed package paths. Retargeting the local link
refreshes installed `file:` packages before checkout code consumes them. An older Android
scaffold moves `canvas_jni!` to `exact-painted`; an authored dependency form gets the manual
edit in the report. `update` also reports lock drift; `bun exact.mjs lock` refreshes it.
The next native build refreshes `.exact/shells/` for the selected checkout. Run
`bun exact.mjs update` to refresh the launcher. Current launchers refuse a
checkout switch while an Exact build or Rust check holds the workspace. Stop
older builds and dev loops before switching. They can still overwrite the
generated files while a new build is using them.

Keep scratch files in `.exact/` and helper scripts you commit (a screenshot comparer) in
`tools/`: neither makes the build stale. Other files you add may (a Python helper under
`scripts/`, a JSON file `app.ts` imports). Nothing the app reads belongs in `tools/`: an edit
there never counts as a change.

**To check a screen against a reference** (the original's screenshot, a design), drive to it and
take `"screenshot .exact/home.png compare ref/home.png"`: it says in text, node by node, where
the two differ, and draws `home.diff.png`, so neither picture needs viewing. On the web,
`agent web --url /item/7` opens at a page, and a capture of the whole page compares at its height.

`agent ios` is the app as a person sees it, UIKit's bars included, with screenshots a pixel a
point (`--scale 3`: the device's): no other simulator tool is needed ([driving iOS](recipes/ios-driving.md)).

## Upgrading an inherited app

To upgrade an inherited app, run these commands from its directory (`contract migrate`
rewrites retired Contract syntax):

```sh
bun exact.mjs update
bun exact.mjs contract migrate app.contract
bun exact.mjs lock
bun exact.mjs contract build app.contract --json --errors-only
```

Since 2026-12-06 the build refuses the earlier safe-area forms (`-exact-safe-area`,
`env(-exact-<region>-inset-*)`, `-exact-scroll-edge-effect`), which `contract migrate` rewrites;
the [safe-areas recipe](recipes/safe-areas.md) says what reads differently.

Since 2026-10-16, Snapback mutation sources with a bool `ok` field return
`{ok: true}` on success. Replace `return {ok: false}` replies with
`throw refused({code: 'FULL', message: 'No room'})`, importing `refused` from
`./snapback4/snapback.ts`. Return a literal `{ok: true, ...}` on success; for a
shared helper, annotate its return type as `Result<'source'>` (using the mutation's
source name and importing `Result` from `./app.contract.d.ts`), or preserve the
literal with `ok: true as const`.

Render the refusal by extracting the option:
`match failure(slot) { case some(f) => f.code, case none => "" }` (use `f.message`
for its explanation). The mutation's `then` runs only on success.

## Platform checks

Read the app's AGENTS.md and `app.json` before choosing a host. Once the features
work, check each target platform; a native-only app does not need a web build. If a
required tool, device or simulator is unavailable, report that target as untested.

For a native-only app, keep the native targets in `app.json` and remove the
`web` entry from `host`, `deploy.store` and `deploy.binaries` wherever present.
Check your deployment targets before editing them. With any web entry left,
or no targets at all, `bun exact.mjs verify` defaults to web. A plain
`bun exact.mjs update` preserves your edits. The web tools remain available,
so `update --without web` refuses to remove them.

With only macOS declared, `verify` checks semantics. Run `bun exact.mjs test macos`
to exercise the app. To keep web verification in a Rust app, put Mac-only
dependencies under `[target.'cfg(target_os = "macos")'.dependencies]` in
`data/Cargo.toml`. Guard their imports and calls with `#[cfg(target_os = "macos")]`
and provide a web implementation for the same sources.

|Target|Checks|Open the app|
|---|---|---|
|Web|`bun exact.mjs verify web`|`bun exact.mjs web`|
|iOS|`bun exact.mjs verify ios`|`bun exact.mjs ios --run`|
|Android|`bun exact.mjs verify android`|Start `bun exact.mjs web`, then run `bun exact.mjs android --run --url http://127.0.0.1:8765/` in another terminal.|
|Windows|`bun exact.mjs verify windows`|`bun exact.mjs windows --run`|
|macOS|`bun exact.mjs test macos`, then `bun exact.mjs agent macos --chrome platform "clock data" "screenshot .exact/mac.png window"` (`check` is the web's and iOS's)|`bun exact.mjs mac --run`|
|Linux|`bun exact.mjs linux`, then `bun exact.mjs test linux`|Run the binary the build prints from a Wayland desktop to open a window (an X11 window on Xorg is checked under Xvfb: a window, painting, basic input), or from a DRM/KMS console for full screen. For a headless screenshot, run `bun exact.mjs agent linux "screenshot .exact/linux.png"`.|

For Android live iteration, use the port the web loop prints. Saving a Contract
or `app.ts` edit updates the running app without rebuilding the APK.

A bare `bun exact.mjs verify`, `test` or `agent` runs on a target `app.json` names:
the web when it names the web or nothing, else the first that runs on this machine (iOS,
Windows or Android; for `test` and `agent`, also macOS on a Mac and Linux on a Mac or
Linux). There is no `verify macos` or `verify linux`. Inspect the launched native app for
features that headless checks cannot exercise, such as hardware capture or native
panels, and say what remains untested. Read the whole verification report:
counted findings can accompany exit zero. Fix app findings for at most three
rounds, then report what remains without weakening the tests.

## Look it up

Look up what the nearest pattern (a tested app) lacks:
`contract vocab` prints each name's answer in turn, a keyword, tag, function or part as well as a
recipe (`docs/recipes/<name>.md`, whole), so one call fetches what a screen needs:

```sh
bun exact.mjs contract vocab list-rows search swipe            # a list with search and delete
bun exact.mjs contract vocab for match persist grouped-form choice   # keywords, a settings form
bun exact.mjs contract vocab timers dates-and-days task        # a timer, a day's log
```

For Expo Build, use [iOS](recipes/expo-build-ios.md) or [Android](recipes/expo-build-android.md).

|Pattern|Already has|
|---|---|
|`one-screen`|a tracker: a total, quick-add buttons, a dated log in a file|
|`dashboard`|a summary, bars, dated rows, an add sheet that validates, two columns|
|`list-detail`|search, a detail, an add sheet, a delete alert, empty states, SQLite; split when wide|
|`tabs`|tabs with a badge, a stack in each, a saved set kept with `persist`|
|`rest`|its own server, polled; a signed-in person (`rest-backend`, `fetch-loading-error`, `after-a-write`)|
|`site`|a website: a sortable `table` built ahead and filtered by a `select` in the query, a page per item rendered per request with a `dl`, a not-found page, a footer, an API's origin as a setting (`website`)|

|Not in a pattern|Look up|
|---|---|
|an entry or settings form|`grouped-form`|
|a sheet that edits the row tapped, filled with its values|`edit-sheet`|
|rows added and removed in a form|`editable-rows`|
|JSON from an HTTP endpoint (a `GET`, a GraphQL query) with no data module, so no JavaScript engine|`declared-source`|
|a write that may be refused|`after-a-write`|
|a slow screen, transition or hitch: measure, and whose it is|`performance`|
|startup and navigation metrics, events, errors and user feedback in Expo Observe|`observe`|
|a failure the person must acknowledge (an alert with OK)|`error-alert`|
|tabular digits: numeric columns or values changing in place|`numeric-readout`|
|a number field, a stepper's `step`|`number-field`, `stepper`|
|a pick from six or more options (a picker)|`select`|
|a chat that opens at its newest message|`chat-thread`|
|a chat header with an avatar, and day pills|`chat-header`|
|a voice note's waveform, a bubble's tail (SVG in a row)|`waveform-and-tail`|
|data the app ships and only reads (a JSON file `app.ts` imports)|`shipped-data`|
|keeping each feature's data sources in its own file|[`feature-sources`](recipes/feature-sources.md)|
|unit-testing `app.ts` with `bun test` (faking `fetch` and `@exact/*` packages)|[`unit-tests`](recipes/unit-tests.md)|
|a floating button, a pinned row, a scroll bar's place, the keyboard, an iPhone Duo's hinge|`edges`|
|a long list or grid that loads more|`long-lists`|
|a large local history with live arrivals and offline sends|[`large-live-list`](recipes/large-live-list.md)|
|a document or article longer than a screen, a long Markdown note|`long-text`|
|a welcome at first launch|`first-launch`|
|a tip that teaches a control until it is used (TipKit)|`tips`|
|records kept across launches, a saved library (`state` holds values, not records): a JSON file, SQLite, grants|`files-and-grants`|
|dice, a shuffle, a random pick or name (Contract has no `random()`: copy the recipe's `roll`)|`random-rolls`, `random-and-shuffle`|
|location, or anything the person must allow|`permissions`|
|another wide layout, a chart|`web-look`, `responsive-columns`, `content-design`|
|a mini player above the tab bar (UIKit's tab bar accessory on iOS 26 and later)|`mini-player`|
|a video that keeps playing from a card into its detail and back (`portal`)|`keep-a-playing-video`|
|a video, a looping hero clip, a song (the `video` and `audio` elements, with a `poster`)|["Sound, MIDI and media"](contract-for-agents.md#sound-midi-and-media)|
|a map, the camera (drawing is boxes and SVG, not Swift)|`native-views`|
|calibration for an open camera track, from a package|[`camera-calibration`](recipes/camera-calibration.md)|
|opening a web page over the app (a checkout, a help page)|`in-app-browser`|
|a shared server (Snapback): wiring, tests, sign-in|`snapback`, `snapback-tests`, `snapback-auth`|
|sign in with Google, Microsoft, Auth0, Okta or another OAuth provider|`oauth`|
|a Convex backend: live queries, mutations, actions|`convex`|
|a Supabase backend: anonymous and Apple sign-in, tables, Storage, Edge Functions|`supabase`|
|a website: serving it (`serve`, which renders a `render=request` page per request), a setting, a deep link|`website`|
|ports, Bun, Chrome and its stores|`ports-and-browsers`|
|porting an app, a release build, helpers sharing a port|`porting-and-release`|
|a release build for a phone: the commands, signing, where the artifact lands|`mobile-build`|
|updates an installed app takes over the air: the key, `deploy` in app.json, the first stream, `deploy`, `push`, an "update ready" banner|`over-the-air-updates`|
|a metronome, drum machine, sequencer or MIDI app: sound, MIDI, a transport (built in; write no native audio module)|`sequencer`; ["Sound, MIDI and media"](contract-for-agents.md#sound-midi-and-media); `apps/metronome`|
|transitions, keyframes, exit and layout animation|`motion`|
|brand colours, light and dark, icon tokens|`theme`, `forma`|
|an icon: in a button, a tab, beside a label (a symbol, never a character such as ▦ ☏ ★ or an emoji)|`symbols`|
|a module in Swift that `app.ts` asks (a resource that reads `native.available` or calls `native.call` keeps its answer across launches); a value a launch gives is a setting, not a module (`contract vocab env`)|`native-module`|
|a WGSL fragment shader on a canvas, including a Shadertoy port|`gpu-shader`|
|a canvas drawn in Rust on the GPU (a `Surface`): a crate beside app.json, in a workspace exact2 generates|`gpu-module`|
|a GPU module whose crates call into Java on Android: the app's Java VM and `Context`|`gpu-module-android`|
|data answered in Rust instead of `app.ts` (`exact new --rust`, app.json's `rust.data`)|`bun exact.mjs docs Rust data sources`|
|app.json keys, `assets/`, the `modules` folder|`app-json`|
|localised copy and plural strings (`t()`, `strings/<locale>.json`)|`t`, `rtl`|
|labels in Arabic, Hebrew, Persian or Urdu, laid out right to left; a second language|`rtl`|
|an action Siri, Shortcuts or a browser's agent calls (a `tool` line and its face)|`tools`|
|a button outside the app: Control Center, the Lock Screen, a Quick Settings tile; recording from one|`system-controls`|
|a phone manifest: orientation, appearance, HTTP, a public setting|`phone-manifest`|
|a section of the long guides, whole, by its heading|`bun exact.mjs docs <heading words>`|

The others are named for their topic (`timers`, `money`…).

**A name in question:** `bun exact.mjs contract vocab` prints the card, or read `docs/card.md` (the same
text): every function, tag, part's call, test step, and how to do a screen, sheet, timer, colour,
data, test. A lookup is for a name the card lacks or a compile error;
`docs/contract-for-agents.md` and `reference.md` by section (`bun exact.mjs docs tabular numbers`
prints one with its path and line); `apps/shelf` is a whole app.

## One screen: the view, its data, its test

`app.contract` is the view, `app.ts` its data module, `app.test.contract` its tests. A
screen is a route: its `header` the iOS navigation bar (the Mac window's title and toolbar) over the `scroll` its
`navigationScroll` names (`one-screen`; more screens: `contract vocab screen`). A location's
fragment is the same screen: `/item/7#moves` opens at its `id="moves"` once its data has arrived,
and a `link href="#moves"` goes there. Every host, the web
too, hides a stack's covered routes itself (not the page under a sheet, nor a wide split's list
beside its detail); `for e in stack(nav)` keeps them mounted with their scroll, which `[top(nav)]`
loses. A query follows the path, its value encoded:
`` path("home") + `?q=${encodeURIComponent(v)}` ``. This list takes the scroll's place:

```contract
shape Item
  id: string
  title: string
  done: bool

shape Reply
  ok: bool
  error: string

fn leftText(n: number): string = `${n} ${n == 1 ? "item" : "items"} left`

component Groceries
  state draft = ""
  resource groceries = loadItems() as shape Item[] else empty()
  mutation added as shape Reply refreshes groceries then afterAdd
  mutation saved as shape Reply queue refreshes groceries
  derive left = groceries.filter(i => not i.done).length
  derive addError = match added { case some(r) => r.error, case none => "" }

  action edit(v: string)
    draft = v
  action add
    if draft.trim() != ""
      send added = addItem(draft.trim())
  action afterAdd
    if addError == ""
      draft = ""
  action toggle(id: string, done: bool)
    send saved = setDone(id, done)

  view
    list id="items" appearance="auto" listStyle="inset-grouped" flex=1 min-height=0 testId="app"
      section
        row gap=8 align-items="center"
          column flex=1 min-width=0 gap=4
            input value=draft input=edit submit=add placeholder="Add an item"
              aria-label="New item" testId="draft"
            if addError != "" and not pending(added)
              text addError font="-exact-footnote" color="-exact-system-red" testId="add-error"
          button press=add disabled=(draft.trim() == "") buttonStyle="filled" testId="add"
            text "Add"
      section
        for i in groceries key=i.id
          row
            input type="checkbox" checked=i.done change=toggle(i.id) aria-label=i.title testId=`done-${i.id}`
            text i.title flex=1
        footer
          text (groceries.length == 0 ? "Nothing on the list." : leftText(left)) testId="left"
```

- **Styles.** A colour behind a box is `background-color`; the `background` shorthand is refused.
- **Syntax.** Indent with spaces. Quote units (`width="50%"`); a bare number is pixels.
  Subtract with spaces (`a - b`): names hold hyphens. A view chooses with `if`/`else`, as
  an action does, and repeats with `for x in xs key=x.id` (`for x, i in xs key=x.id` binds the
  index `i` too); no `form` (a field's Enter is its `submit`).
- **Fields.** An `input` handler should update the draft on every edit so live search,
  validation and button enablement follow typing. A text field fires `change` on Enter or
  blur; its handler should normalize the draft. Use `submit` for explicit submission.
- **Expressions** are TypeScript's: what compiles means what it means in TypeScript, and
  what does not is refused with what to write. Nineteen of the web's string and array
  methods are methods (`s.trim()`, `xs.filter(x => …)`), with `xs.length`: `trim`, `split`, `slice`, `includes`, `startsWith`, `endsWith`, `indexOf`, `replaceAll`, `toLowerCase`, `toUpperCase`, `at`, `concat`, `map`, `filter`, `join`, `flat`, `toFixed`, `toString`, `isEmpty`.
  Any other (`trimEnd`, `find`, `sort`) is refused; the rest are functions
  (`first(xs)`, `round(n)`). What differs: no truthiness; absence is an option (`none`,
  `some(x)`, `match`), not `null`; a value never changes (`xs.concat([x])`, a record copy
  `Shape(old, field=value)`); `==` compares lists and records by value; a stored number is
  finite (a `NaN` refuses the commit). Write `n = n - 1` in an action, not `--n`;
  double negation is `-(-n)` or `- -n`. Numeric literals are decimal without leading
  zeroes (`0.5` is valid); write `8`, not `010` or `0o10`.
  A presentation order by one key is
  `sortBy(xs, x => x.name)`, stable (`"desc"` third; a second key is an earlier `sortBy`), not
  `sort`; grouping, joining and a stored or locale order are the data module's, and the view
  names the order it relies on where it reads it (`resource tasks = loadTasksByDueDate()`).
  Nothing runs because a value changed: an event runs an action, which passes its captured
  arguments, then the payload (`toggle(i.id)` gets the bool). Its writes land when it ends, so a
  later line reads the old value: bind the new one (`let n = go(nav, url)`, `nav = n`, read `n`).
- **Data.** A `resource` is a reactive read (`pending(x)`, `failed(x)`); a `mutation` a
  write (`refreshes` re-reads, `then` runs an action: clear the field only on an ok
  reply, as `afterAdd` does). A send is newest-wins, for a value whose late reply should
  be dropped; `queue` sends one at a time, in order, for a log; `parallel` sends each at
  once, for independent writes. A child at a bounded use can own these requests for its
  instance's lifetime; data-sized list rows take values and actions through `props`. For
  a newest-wins mutation, the action that sends it must not also assign its slot to
  `none`: assignments commit after sends and can discard its new reply. Hide an old error
  with `pending(added)`. `none` means the slot contains no reply, not failure; use
  `failure(added)` to show request failures and match the reply to handle a domain refusal.
- **Loading.** Show "loading" on `not current(x)`, which is false while `x` shows an answer to
  other arguments, not on `pending(x)`, which a refresh sets too. `resource x = src(id) when
  id != ""` asks nothing until its condition holds (nothing selected, a page not open), and asks
  again each time it turns true.
- **Refreshes.** Include every resource the write changes (`refreshes groceries, counts`).

**The data module** answers each source with exactly its declared shape: an extra
field fails a resource or voids a mutation’s reply, whose slot keeps its old value.
Type the function returning a reply (`Promise<Result<'post'>>`) so the build names
an extra field. It reaches only what its `grants` name. A value fixed at build, such as an
API's origin, is `const API = import.meta.env.API_BASE_URL` in a top-level const of `app.ts`
or an app-local module it imports transitively, the name declared
in `app.json`'s `env` ([your own REST server](recipes/rest-backend.md)). Type-only imports
read no settings.
A failed read should fail its resource so Exact can retain its previous answer; a mutation may return
a shaped domain refusal for its action to handle
([fetch with loading, error and retry](recipes/fetch-loading-error.md)). The clock and
randomness are refused there; time comes as an argument. A date from a value
works (`new Date(ms)`, `Intl.DateTimeFormat`). `console.log` appears in the agent’s
`logs`, its last lines in a failed test’s notes, and the device’s log, in a release build too,
where anyone with the device can read it: keep tokens and personal data out of it. It imports its own `.ts`/`.js` and pure-JS npm
packages (ESM or CommonJS, a `browser` build first); one needing Node (`fs`, `Buffer`), the DOM or a native
addon — or calling forbidden globals such as `Date.now`, `setInterval`, `window`, `document`, `navigator`, or `process` anywhere in `node_modules` — is refused by name. Type an untyped one with `@types/<name>` or `declare module '<name>';` in a `.d.ts`.
Use [feature sources](recipes/feature-sources.md) to compose `app.ts`'s answer table from feature files.

```ts
import type { Answer, Result, Sources, Storage } from './app.contract.d.ts';

export const grants = 'fs.read app:/data/items.json\nfs.write app:/data/items.json';

type Item = Result<'loadItems'>[number];
const FILE = 'app:/data/items.json';
const load = (storage: Storage): Promise<Item[]> => storage.fs.readFile(FILE).then(
  (bytes) => JSON.parse(new TextDecoder().decode(bytes)),
  (e) => { if (e.code === 'ENOENT') return []; throw e; }); // no file yet ('bake', the build, passes)
const save = async (storage: Storage, items: Item[]) => {
  await storage.fs.atomicWriteFile(FILE, new TextEncoder().encode(JSON.stringify(items)));
  return { ok: true, error: '' };
};

const sources: Sources = {
  loadItems: (_args, _store, storage) => load(storage),
  addItem: async ([title], _store, storage) => {
    const all = await load(storage), same = all.find((i) => i.title.toLowerCase() === title.toLowerCase());
    if (same) return { ok: false, error: `${same.title} is already on the list.` }; // a refusal is a reply too
    return save(storage, [...all, { id: String(all.length + 1), title, done: false }]);
  },
  setDone: async ([id, done], _store, storage) => save(storage, (await load(storage)).map((i) => (i.id === id ? { ...i, done } : i))),
};
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
```

This file example assumes one writer. A read followed by `atomicWriteFile` is not
a transaction: another tab can save between them. For an editable collection, use
`pattern list-detail`, which changes individual SQLite rows and enforces unique
titles in the database.

**The tests** drive by `testId` on every host, each from empty client storage. An
owned server restarts empty for each test, including with `database: false`. Remote
servers stay shared. Only `test` and `agent --test` share an ancestor's server, saying so;
`verify` refuses an answering local server, including an ancestor's:

```contract-test
test "an item is added, a repeat refused, checked off and kept"
  type "draft" "Milk"
  tap "add"
  clock data
  expect text "left" == "1 item left"
  type "draft" "milk"
  tap "add"
  clock data
  expect text "add-error" == "Milk is already on the list."
  expect text "draft" == "milk"
  tap "done-1"
  clock data
  reload
  expect state groceries.0 .done == true
  expect text "left" == "0 items left"
```

On Android, `agent` and `test` forward the app server's loopback port to the
selected device. Set `ANDROID_SERIAL` to choose among attached devices.
This also works when `agent` finds a server already answering. The last drive
using a mapping Exact created removes it. A mapping you set up stays in place,
and a conflicting one stops the launch.

Every step, launch line and `verify` flag is on the card. To unit-test `app.ts` sources directly with `bun test` (including apps that import `@exact/*` packages), see [unit tests for `app.ts`](recipes/unit-tests.md).

Interactive web drives also accept `reload` (keeps storage and fetch faults) and
`pick <input-id> <path>`. `agent web --help all` lists driver capabilities.

Each mutation source request adds one millisecond of UI virtual time after the
step, including timer mutations issued during that advance. Reads and
continuations add none; arguments within an atomic action keep its clock
snapshot. The backend’s clock stays its own.

| To assert | Write | Not |
| --- | --- | --- |
| A node is there, or not | `expect tree has "<testId>"`, `expect tree missing "<testId>"` | `lacks`, `contains`, `not has`. It matches a `testId` only, never a label or text, unlike `tap` |
| A node's text | `expect text "<testId>" == "the whole text"` | `contains`, `!=`. The text is compared whole, and a node with no text of its own reads its descendants' joined: a row's testId reads its buttons' labels too, so put the testId on the text node |
| State | `expect state lib.notes.0.title == "Milk"` (`grid.0.1` reads two list indexes; a drive's `clock until state` takes the same path), `== []`, `== ["a", "b"]`, `== none`, `== true`, `!= "hint"`; numeric bounds `>= 90`, `<= 110`; literal alternatives `in 0 1 2`. Each also takes `state <path>` on the right: `expect state pinned == state locked`, `expect state mode in state allowedModes` | an arbitrary expression on the right |
| A failed resource or mutation request | `expect text` on the view's `match failure(x) { case some(f) => f.code, case none => "" }`; `failed(x)` accepts either slot | `failure(x).code` without extracting the option. A thrown refusal is a request failure; an authored `{ok: false}` is a normal result |

On iOS, `layout` measures the navigation bar for a projected `header`, its placed buttons, the search text field, and the title. For system Back in a horizontal bar, use `expect layout "back" width >= 20`. A plain heading reports its visible title label when UIKit provides one identifiable frame. Otherwise the heading keeps its authored box. A tab bar and each tab UIKit can identify report their drawn boxes. When the navigation bar is hidden, the test reads the authored header and buttons. AppKit reports a window toolbar item’s geometry as system-owned.

## Pitfalls that cost the most

1. **Styling a platform control.** Paint (`background-color`, `border`, `font-size`)
   on a `button`, field or bar makes it your box. Emphasis is a part (above) or
   `buttonStyle="filled"` on the screen's main action. A `button` with no
   `buttonStyle` is the platform's: tinted text on iOS, so one that must read as a
   button there says `"bordered"`, and Cancel or Edit says nothing. A field on its own is
   the platform's bordered one; a document's own text (a note's title and body, as Notes
   draws them) says `border="none"`, and a chat's composer is `chat-thread`'s.
2. **A `header` holds a heading (`h1 "Title"`), a text with words after it (the subtitle)
   and buttons** (or a search field, a `tablist`). On iOS a button or link holds one
   symbol, one text or both, directly or in plain layout boxes. Write `color` on the
   button. The bar also holds a one-part badge and a readout (`role="status"`) of words,
   symbols, dots and one spinner, drawn as written with no glass. Anything else (a
   spinner or a picture alone, a second text with words, a switch, a button with a dot
   beside its label) fails the build of an app that ships iOS (`lower-header-item`).
   Put it below the `header`, or say `navigationBar="none"` and draw the header yourself. Inside a box around the heading, only the title shows. Android's top app
   bar and tvOS's bar leave out a readout. Android projects a plain-text subtitle but
   leaves out glyph-line subtitles, the avatar and the tap on the title. The Mac draws
   the header in the page for a readout holding a spinner. `header-item-left-out` names
   each, but the title's own parts, for the
   targets you ship. A readout's automatic size is at most a third of the bar's width
   and 44 points high, a trailing or bottom margin is not kept, and it takes the page's
   type and colour (write the `font-size` and `color` you want). Desktop Linux and the
   web draw the header as written. A control fixed under the bar goes with an inline
   title (`h2`); one that may scroll away, in the list's first section.
3. **`width="100%"` with padding overflows**, as in CSS: drop the width; a `flex=1` field
   takes `min-width=0`.

Consecutive `match` blocks in an action all run in order. Nest a match in the
selected arm, or use `if`/`else`, for exclusive paths. Action reads still see
the state from the action’s start.
