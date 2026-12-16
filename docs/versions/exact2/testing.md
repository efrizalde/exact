# Writing Exact's tests

How to write and change a test in this repository so that it stays trustworthy
and fast. Stage your files and run `bun scripts/gate.mjs` before landing.
It is the only blocking gate: at most 30 seconds warm after a one-crate edit
(`rules/RULES.md`). Every part runs after failures, and the command prints each
part's time and the total. Provisioning and the first compile are cold costs.

The gate checks formatting, caps, boot, default-member compilation, the unit
tests of number text, colour, motion, plan, Contract syntax and types, and its
own Bun control tests. Full build, tests, lint, workspace and wasm checking,
semantic difftests, app drives, XCTests and platform builds run hourly. Run the
gate, push, and fix what the hourly lane attributes to you. Use a targeted local
test or drive to investigate; it does not add another blocking check.

## Principles

- **Tests MUST be reliable.** Prioritize reliability over speed, although both
  are important. Optimizing a test to run faster must keep or strengthen the
  semantic correctness of the test.
- **Conscientiously identify the unit and the integrations.** Decide what a test
  covers: one function, one crate, a host over the runner, the whole app, etc.
  Test behaviors at the lowest level that exhibits them. Test an integration
  between subcomponents only where the test is about that integration.
- **Combine semantically related checks.** Combine semantically related tests to
  reduce the number of setups.
- **Deduplicate.** Delete tests that truly check the same thing.
- **Delete vacuous tests, with care.** A test that asserts nothing about this
  repository's code (a check of Foundation's `Timer`, say) or truly does not test
  anything meaningful is unnecessary. Read it first: an assertion can hide in a
  helper.
- **No external I/O unless it is the point.** External I/O is relatively slow
  and unreliable. A subprocess, a network call, a real file or a nested build
  costs time and adds ways to fail. Tests that use compiled fixtures should use a
  binary the lane has built (below).
- **Keep coverage.** A randomized test, a fuzz loop or a stress test keeps its
  seeds and iteration counts. Change compiler optimization levels only for a
  whole test suite or when the intent is to test a specific optimization level.

## Whose failure it is, and what has run

- **`bun scripts/affected.mjs`** lists the suites a branch's changes can affect
  (the working tree included) and how to run each. `--run` runs the selected
  Cargo and Bun suites, and `--why <suite>` shows the changed file that
  selected a suite and how the suite reaches it. A suite's inputs come from
  its sources: Cargo's dependencies, imports, and the paths, packages, apps
  and platforms its tests name. The hourly lane makes the same selection over
  all commits since its last run, keeps a failure until a run covers it again,
  and runs every step in full at least daily. It checks the newest tip once,
  then bisects each new failure through the commits that can affect it. Probes
  keep the failing affected suites and their prerequisites; a compile failure, unavailable
  prerequisite or timeout cannot count as a passing test. The lane confirms
  a reproduced failure and a pass at its actual parent before assigning a commit.
  An obstructed probe reports an unresolved range. Results and probe logs stay
  in the lane's `target/async/`; issues and git notes carry the attribution.
  For a test to be selected when what it reads changes, name what it reads: a
  path (from the root or from the test's own directory), `--app <name>` or
  `resolveApp('<name>')`, `-p <package>`, or the platform in the call that
  drives it (`spawnSync('bun', [agent, 'ios', …])`, `open({ host: 'web' })`).
  Shared code (`scripts/`, a library) that names an app by name, or another
  platform's host, is taken to build or drive what its caller asks for, so a
  test that relies on it reading a particular app must name that app itself.
  `--audit <suite>` runs a suite with every unit outside its inputs unreadable
  (`sandbox-exec`), to find a read the selection misses. It sees what the suite
  reads as it runs, not what an earlier build read: a file a Rust crate
  includes (`include_str!`, `#[path]`) or a build script's input shows only
  when the audit builds that crate again.
- **`bun scripts/known.mjs -- <command>`** runs `cargo test …`, `bun test …` or
  `bun host/apple/build.mjs --test …` and, when it fails, sorts each failing
  test against the async lane's record of origin/main (LLP 1146 D1): **known**
  (it fails there too, with how often it failed in the lane's last ten runs),
  **new** (the lane ran it there and it passed), or **unknown** (no lane run
  there covers it). The exit status stays the command's. The lane attaches what
  each commit's checks found to that commit as a git note
  (`refs/notes/async`, tier 2's `async2`), which it fetches from origin.
- **`bun scripts/evidence.mjs --app <name>`** lists the drives, test runs and
  `verify` runs recorded against the app's builds (LLP 1146 D2,
  `<app>/.exact/runs.jsonl`): current while the build they ran on is still the
  host's and still fresh, else stale, saying what changed. It names the hosts
  the branch changed that no current run covers; `--draft` prints lines for a
  diary's Checkpoints or a PR's Test Plan. `evidence.mjs note <host> "<what>"
  [--device "<model, OS>"]` records something seen by hand. Web, macOS and
  iOS-simulator builds are identified; other hosts' runs are listed as
  unchecked. Each identified run keeps its build receipt in
  `<app>/.exact/receipts/`. Traces saved by the web dev server or copied from
  a running app by the driver go in `<app>/.exact/traces/`.

## Waiting

- **Wait on events rather than sleeping for a duration.** A fixed sleep is too
  long on a fast machine and too short on a slow one. Some ways to wait for
  events are:
  - Rust: a channel, a condition variable, a count to observe.
  - The TypeScript executor (`exact-js`): `Module::set_turn_step` times each
    turn as one step of a clock that moves at no other time;
    `exact_render::expire_renders` brings render deadlines to now;
    `Module::hold_compressions` holds compressions until released, and a
    storage wait with only held work in flight runs out at once.
  - Swift: an expectation fulfilled by the callback, or a run-loop pass that
    returns once work has run: `RunLoop.main.run(mode: .default, before:)`.
    `RunLoop.main.run(until:)` waits out its whole slice; on a loaded Mac a
    10 ms slice takes about 80 ms. The XCTests share three waits, in
    `host/apple/tests/ExactKitTests/EventWaits.swift`: `waitFor` waits for a
    condition, `waitForMainQueue` for the blocks already queued on the main
    queue, and `waitForActivation` for what follows a session's first pixel.
  - Browsers: an event or a promise, or the agent's `clock settle` and virtual
    time.
  - A drive or an authored test: `clock settle` or `clock data` for what the
    app has in flight. A stream counts as landed when its first mapped value
    commits (LLP 1016.000 D5), so for state a protocol reaches later (a socket's
    READY after its HELLO) use `clock until state <path> == <literal> within <ms>`.
    The clock stays frozen while it polls `state` on real time, and a miss
    names the last value. `clock data` lands replies and runs answer timers
    already due at the current virtual time. Future answer timers and app
    `after` and `every` timers stay pending. The wait before a test's first
    step uses this same rule. `clock settle` can advance to an `after(1, …)`
    task even when it was armed at mount and no motion is running.
    Use `clock +N` to advance to a timer's due time directly.
- **Poll only when nothing notifies, and poll cheaply.** Every 50–100 ms, with a
  limit of tens of seconds that only stops hanging tests. A shorter interval can
  be considered for state that is cheap to read in the test's own process, when
  the poll significantly affects the test's speed. In a browser,
  `setTimeout(fn, 0)` is already throttled and coalesced: HTML clamps it to at
  least 4 ms once nested five deep, and browsers slow and batch the timers of a
  hidden page. A check that something did *not* happen should wait until the
  work it watches has ended (a count of operations in flight, a join) and then
  check.
- **A stream that stays quiet for minutes needs `timeout: false`.** Bun's `fetch`
  times out a response that is quiet for 5 minutes, its default. On Bun 1.4.2
  the body's reader rejected with `TimeoutError` after 6 quiet minutes, and a
  `readline` iterator over `Readable.fromWeb(response.body)` only stopped, with
  no line and no end. A test that reads an event stream through a longer quiet
  passes `timeout: false` and bounds the wait itself, as
  `host/web/deep-link.test.mjs` does for a dev loop's stream.
- **An iOS XCTest that hangs fails at its time allowance.** `build.mjs --test --ios`
  sets the default per-test execution time allowance to 600 s: a test still
  running at its allowance fails with "Test exceeded execution time allowance",
  and the run goes on with the next test in a new process.
- **Keep waits simple.** A wait reads as one condition and one bound. If
  observing an event needs a new hook, the hook is small and read-only (for
  example `Module::storage_in_flight`).

`clock settle` can advance virtual time for the host's motion. The amount
can differ across hosts. For an exact time after settling in a host-driven
test, seek forward to a time in milliseconds since launch.

```text
  clock settle
  clock 30000
```

Choose a seek that issues no mutation requests if the next step needs to read
the exact time. The test driver adds 1 ms per mutation request after each step,
including requests issued by timers during a seek. The headless semantics
verifier checks the test prefix before an absolute `clock` step.

The host measurements below use a 200 ms opacity transition, two sheet
entrances and immediate source replies.

| Host | `clock settle` for opacity | `clock settle` per sheet | `clock data` |
| --- | --- | --- | --- |
| Web JS | 200 ms | 400 ms | 0 ms |
| Web wasm | 200 ms | 400 ms | 0 ms |
| Headless Linux | 200 ms | 0 ms | 0 ms |

On iOS, `background 1000` in a drive or an authored test opens Settings,
waits one second after the app reports leaving the foreground, and brings
the same app back. The next step runs after its foreground notification.
This exercises UIKit's scene callbacks on the system clock. A drive on the
virtual clock retains its virtual time.

On the Android APK, `background 1000` presses Home, waits one second from
the activity's stop and brings the same task forward. The next step runs
after the original app resumes. `rotate landscapeLeft` sets Android's user
rotation and waits for the app to report the turn. When the drive ends it
restores the old angle and auto-rotate setting. A headless drive has no
activity or display to change.

## Structure and isolation

- **Spread independent cases across the CPU cores.** When a test checks many
  generated inputs (random bit patterns for fuzzing against a reference
  implementation, the repository's documents), generate all the inputs first,
  in order, then check them on several threads (`num`'s `tests::par`,
  `std::thread::scope`). Generating first keeps the inputs the same however
  many threads check them. Independent fixtures (runners, kernels) each run on a
  thread of their own.
- **Each test sets up what it uses.** macOS XCTest classes run one per process
  (`host/apple/xctest.mjs`). iOS classes share processes: the bare and hosted
  runs each divide their classes between two simulator clones, and the touch
  run's tests share one hosted process, one after another, except a test that
  says `missing("process", …)`: it runs before them, in a process of its own.
  On a simulator with a hinge, the tests that say `missing("hinge", …)` share
  one hosted process on the simulator itself, opened to 180°. A
  class's tests can fall in more than one run, and the
  classes that precede a class differ from run to run, so a class cannot rely
  on an earlier class. The bundle installs the development composition as it
  loads (`TestsInstall.swift`), so the capabilities a
  development app links are installed before any test; a class that uses one
  development links only by use (media picker, sign-in sheet, numerals, tips)
  installs it in `class func setUp`, and creates what it reads
  (`NSApplication.shared` before `NSApp`). `UserDefaults.standard` is one
  domain for every macOS XCTest process (`com.apple.dt.xctest.tool`): a
  test that sets a key the host also writes gives the host a suite of its
  own (`DeclaredCategories.defaults`).
- **A test's iOS windows end with it.** XCTest keeps every test case, and any
  window it holds, until the process exits, and a hidden window stays in its
  scene, where UIKit still lays it out. As each iOS test ends, after its
  `tearDown`, `TestWindows` takes each window the test showed or added to a scene
  out of its scene and lets go of its root view controller, so a test need not
  hide its windows at its end. A window that has to stay shown for all of a
  class's tests is shown in a scene in `class func setUp` and taken out of it
  in `class func tearDown`.
- **A test puts back the process state it changes.** `AppBackground` keeps
  the last application lifecycle edge it heard for the whole process, so a test
  that posts `UIApplication.didEnterBackgroundNotification` posts
  `willEnterForegroundNotification` as it ends and clears the cache
  (`AppBackground.invalidate()`).
- **Run the classes a change touches.** `bun host/apple/build.mjs --test --only
  FrameHealthMetricsTests,FrameHealthMacTests` builds as a full run does and runs
  only the classes named, on macOS; `--test --ios --only
  FrameHealthMetricsTests,FrameHealthIOSTests` runs iOS classes on a simulator
  (`--sim` picks one). When a branch changes no input of the XCTests but Swift
  files in `tests/ExactKitTests`, `bun scripts/affected.mjs` names, for each
  platform, the classes those files declare or extend and the classes of any
  file that names one of them (a subclass, a caller of a helper), and after the
  push the async lane runs those classes alone. A change to a file of shared
  helpers (one that declares a function, a type or an extension other files can
  use) or to anything else the XCTests read (the host, a fixture, a resource)
  runs every class.
- **A Bun file that mocks a module runs in a global of its own.** Bun's
  `mock.module` replaces a module for the whole process and does not relink a
  module already loaded, so files that mock or import the same module
  (`host/web-js/rt.js`) break each other in one process: a mock that does not
  take can leave a test spinning on the real module, past any test timeout.
  Run several such files with `bun test --isolate` (a fresh global and module
  registry per file) or `--parallel`, which implies it and is how the async
  lane's glue step runs them.
- **Platform availability belongs in Swift.** The iOS run includes every test
  compiled for its destination, including shared classes without an `IOSTests`
  suffix. Guard platform-specific assertions with `#if os(...)`.
- **`exact-apple`'s Rust tests read the metric column of their target.** The
  host says the Mac's column where the target is macOS and iOS's for every
  other (`host/apple/src/scale.rs`), so `cargo test -p exact-apple` reads the
  Mac's on a Mac and iOS's on Linux. State a number the platform sets, such as
  the line pitch of text that says no size, for each column
  (`cfg!(target_os = "macos")`), and after a change to iOS's column run these
  tests on Linux.
- **Mac-wide state is serial.** A class whose file uses the general pasteboard,
  app activation, the mouse location or a screen capture shares one process with
  the other such classes. A window's key status and first responder belong to
  its own process and need nothing. A class that opens a menu that tracks (its
  file observes `NSMenu.didBeginTrackingNotification` with `addObserver(forName:)`)
  runs alone after every other class: beside another test process, its menu
  can close before the test reads it.
- **Helpers are simple and correct under sharing.** A helper shared by tests or
  threads holds no mutable state, or holds it behind one obvious rule (a queue
  index read and advanced with no `await` between, a value drawn before the
  threads start). A browser shared by a file's tests gives each test a context
  of its own.
- **Build once, outside the test, where you can.** A test compiles a Contract
  fixture with the debug `contract` binary the lane's build step has built, run
  directly; not `cargo run --release`, and not a `cargo run` per fixture. The
  compiler's output does not depend on its build profile.
- **A test binary's runners share one source type.** Rust compiles the
  whole runner again for each data-source type a binary boots: 1.75 MB of
  code at `opt-level = 0` and 5 to 8 MB of symbol names, and Xcode 27.2's
  linker cannot write a symbol string table past 2 GiB. The compiler's
  integration tests pass `boxed(source)` to `Runner::boot` and
  `contract::bake` and read it back with `r.source::<T>()`
  (`contract/cli/tests/it/source.rs`), so their crate instantiates one runner.
- **An app's Rust tests are its data crate's.** An app's logic and its Rust tests
  live in `apps/<app>/data`; its `web`, `linux`, `apple` and `android` crates are
  host shells, tested mainly by driving the app (conformance, the smokes,
  `scripts/agent.mjs`). A workspace package without tests sets `test = false`
  and `bench = false` on its library and each binary target, so `cargo test
  --tests` and `cargo build --all-targets` build no empty test binary for it;
  remove both settings when adding the package's first test. `bun scripts/caps.mjs` checks this both ways from
  a scan of the package's sources, so a test that a macro or a generated file
  produces needs a reviewer's eye.

For an iOS simulator drive without a GUI, set `EXACT_SHOW_SIMULATOR=0`. The simulator
boots and runs the app, but the driver opens neither Simulator nor Device Hub.
Use a simulator you created when another person shares the Mac.

Apple agent drives keep iframe website data in memory. Unpartitioned frames share
one store across all sessions in the process, separate from named partitions.
A new drive process starts empty, even when it reuses an Exact scratch-store name.
Ordinary app launches keep their saved website data.

## UI tests

- **Programmatic input over gestures.** Typing text and programmatic presses are
  fast and exact. Use a gesture (a real touch, a drag, a swipe) when the gesture
  is what the test is about.
- **Observe the UI instead of waiting for it.** XCUITest's
  `waitForExistence(timeout:)` and its non-existence counterpart poll with a
  delay of about a second. Query the app's state (`tree`, `state`, an
  accessibility read) for the condition instead.
- **Safe-area tests fill the screen.** Size a UIKit test window to its screen's
  bounds and boot the session at that size. A fixed phone size may stop above
  another simulator's home indicator and correctly receive no bottom inset.
- **A settled UI is a condition.** After a transition or an animation, wait for
  the condition the product itself uses (`Agent.nativeInFlight()` on Apple, the
  agent's `clock settle`), not a hardcoded sleep timeout.
- **Test motion by what a viewer sees.** Hold a layout move to what LLP 1063 D10
  promises with `host/web/motion-check.mjs`, on the boxes it is shown and laid
  out at, sampled under the page's clock, not on its keyframes or its
  animations' names, which a correct rewrite changes. Add a case to the seeded
  scenarios of `host/web/tests/motion-contract.test.mjs` rather than a test of
  its own. What a host paints but does not report, such as WebKit's added
  `translate`, needs a film (`host/web/tests/presence-webkit.test.mjs`).

- **The end of each test is compared with a fresh build.** On iOS, `test` reads
  every shown node's box after a test's last step (`boxes`, in the content of the
  nearest scroller, so scrolling does not count), boots the same state again with
  every view built new (`rebuild`, the dev loop's restart with the app's state
  carried), and reads them again. A box that differs by a point or more fails the
  test: the host kept layout from what happened before, such as a fold and back,
  which a person sees until something re-renders. Fix the host, not the test.
  The runner sizes a virtualized list's spacer (`exact-list-spacer`) from the
  last measurements of retired rows, or from estimates for rows the fresh
  build has yet to mount. The comparison checks the drawn spacer against the
  runner's extent. It adjusts both edges of following boxes on UIKit's pixel
  grid, relative to their enclosing scroller, even if a spacer exists in only
  one capture. It also accounts for the kernel's sticky rule at each capture's
  scroll offset when the rule's scroller and insets agree. A node whose
  animations follow a scroll or view timeline is placed by its scroller's
  offset, and a fresh build starts every scroller at its start: where the
  two offsets differ, that node and what is under it are not compared.
  The restart keeps the focus but not a component's own `state`, so a test whose
  tree is not the same after it (each node's type, props and focus) is not
  compared, with a note, nor is one whose screen does not settle or whose plan
  does not apply again. A component's own `state` that changes only styles is
  not in the tree: when such a test fails, check that state before the host.

For a `contextPopover` source, use `tap <source> drag 0 0 press 1000` under
`--touch platform`, then `clock settle`. `tap <action>` selects UIKit's
row. An explicit `tap <root> at <x> <y>` on UIKit's backdrop dismisses it;
settle again before checking that `state.navigation.popover` is null.
`tap <source> contextmenu` delivers the recognized event and does not
qualify a real long press. `scripts/smoke-touch.mjs` covers ordinary and
projected grouped-list sources in both timing modes.

A real drag with `during` ops fails when the touch runner finishes before a
dispatch-log read sees the touch begin. The failure carries the aim, the injection
result and the log, and says whether the touch began and lifted. The log's `t` and
`dispatched` are seconds on the mach clock of `UITouch.timestamp`; the injection's
`end` is wall-clock milliseconds, so do not subtract one from the other. A dispatch-log
read, operation or clock step still pending a second after the runner finishes stops
the app's carrier, and the failure names it.

With an iOS session using `touch: 'platform'`, `await session.back({ native: true })`
locates UIKit's Back button through XCTest inside the active navigation container
and taps it. Embedded sessions target their own container. The driver refuses missing
or ambiguous containers or buttons, so it cannot choose another session's Back.
Settle the session and assert its resulting route or screen.
The ordinary `back()` invokes the platform's handler;
it does not establish touch delivery. XCTest can wait a minute for the app and another
minute for SpringBoard to idle before tapping, so the native call has a 150-second bound.

`ModalStackIOSTests` also drives UIKit's animated `popToViewController` to
check multi-entry Back in primary and presented stacks. It asserts the retained
controllers and the router's chosen visit, including return to the sheet root
without changing the background stack. It also checks that header search commits
and blurs once before dispatch and keeps the typed query, newer app navigation
wins during a pop (including navigation from blur), and an unmapped destination
restores the declared stack.
A test exercises UIKit's registered search-cancellation action and the controller
dismissal used by Duo's inner-display Close, including dismissal in a presented stack.
It checks that cancellation clears the live and committed query, commits once and
keeps the route. It repeats cancellation after the Search key dismisses the keyboard
and checks that no second blur is sent.
The runner tests distinguish visits with the same URL and reject stale or
cross-tab jumps. These tests use UIKit's public stack API; they do not establish
activation of its Back-history menu.

`ModalStackIOSTests.testBackHistoryMenuInThePrimaryStack` and
`testBackHistoryMenuInThePresentedStack` use the XCTest touch runner to hold the
active stack's Back control for 0.8 seconds. They require an exposed menu before
selecting a destination, then check controller and visit identity with repeated
URLs, with and without authored navigation. A missing menu keeps its accessibility
snapshot and reports an unqualified interaction as a skip.
On iPhone 18 Pro and iPhone 17 with iOS 27.0, and on a closed iPhone Duo with iOS 27.1,
the long press performs an adjacent Back in both fixtures and exposes no menu.
Nonadjacent selection, repeated-URL identity and authored navigation through the
menu remain unqualified there.

Tests that declare `missing("hinge", …)` need an open iPhone Duo's scene. A Duo
simulator boots closed, and a clone is a boot. So on a simulator with a hinge the
runner opens the selected simulator to 180° with the Duo smoke's hinge helper,
runs these tests on it without clones, and closes it again. In that run
`missing("hinge", …)` fails its test, as any other missing prerequisite does.
In every other run it skips, under `EXACT_REQUIRED=1` too.

Tests that declare `missing("touch", …)` run on the selected simulator without
clones, so their fixture and the touch runner share one screen.
A touch test calls `TouchRunner.waitForWindow` on a window it has just shown before
its first gesture: a gesture sent as the window is shown often misses it.
A test that needs the device turned asks the touch runner (`{"op":"orientation"}`,
`TabsIOSTests.turn`) and turns it upright again in its `tearDown`: the next test
gets the same simulator, and UIKit refuses a scene's own request to turn on an iPad.
A touch test whose real touch must reach a window over the keys' picture also
declares `missing("process", …)` and checks that no keys have shown in its
process (`TestKeys.shown`). The runner (`iosTestRuns`) runs it before the other
touch tests, on a touch runner no drive has used. On the iPhone 18 Pro with
iOS 27.0, once another test's keys have shown, a later test's window receives
no real touch over the picture, while an app makes its window before its keys
ever show. After the keyboard tests it failed in a process of its own too, on
the same simulator and touch runner. One such test is measured: a second would
run after the first's keys. The bundle
starts the keyboard's window watch as it loads (`TestKeys.install`), as an app's
first `ExactView` does before its keys show.

With `EXACT_SIM` naming an iPhone Duo, rebuild Duo Lab and the host fixture, then run
`bun scripts/smoke.mjs duo --only navigation,navigation-gestures,host-navigation`.
These legs cover native Back taps, completed and cancelled edge and content swipes,
and Back in independent embedded sessions. The gesture checks observe UIKit's held
interactive transition and check content clearance within the moving route. After
release they assert the route, draft, focus and scroll position. UIKit owns the
[content swipe recognizer](https://developer.apple.com/documentation/uikit/uinavigationcontroller/interactivecontentpopgesturerecognizer).

`--only secondary-navigation` checks an unfolded Duo's centered UIKit sheet
with its own navigation stack over a background stack that also has Back.
It covers native Back taps, completed and cancelled edge and content swipes,
the secondary editor's focus and draft, destination scroll restoration, and
horizontal clearance during the gesture. The sheet's root refuses a native
Back tap rather than targeting the stack behind it.

`host-navigation` also opens the sample host fully open with `EXACT_HOST_COLUMNS=3`.
A `UIStackView` places a native label in a leading column before the two sessions.
The smoke checks that the three columns are equal across the width the stacked
panes fill, with the middle pane across the display's middle and the trailing pane
at its end. In each pane it then exercises native Back taps and completed and
cancelled swipes from the leading edge and the content. It checks each stack's
draft, focus, scroll restoration and horizontal clearance, that editing and
interactive Back keep the session's size and the editor's route in its column,
and that the other stack stays unchanged. The host uses UIKit's
[custom containment](https://developer.apple.com/library/archive/featuredarticles/ViewControllerPGforiPhoneOS/ImplementingaContainerViewController.html)
for this fixed arrangement; native Split View's adaptive column selection remains
a separate coverage limit.

The runtime refuses a host call made from a callback it waits on
(`Owner.shared.callMain` inside `Owner.shared.sync`). To test a report made there,
change the native state inside that pair, then wait for the runner to apply it
(`testACoverFromAServedCallbackReachesTheRunner`, `testAReportWaitsForTheServedCallbackToReturn`).

## Browsers

- **Launch Chromium through `chromium()`, never by a path.** It
  (`scripts/agent-launch.mjs`) answers `CHROME` when it is set (a browser that
  is not there is reported as unavailable), else the Chromium that Playwright
  pins in `package.json`: by default its headless shell, which on an M5 Pro
  launched in 74 ms against the full build's 185 ms and used 263 MB of memory
  against 939 MB (the medians of 7 launches, every process of the browser
  counted). `exact setup` installs both builds (`bunx playwright@<version>
  install chromium chromium-headless-shell` does the same). A test that
  launches it registers through `engineTest.chromium` or `need('chrome',
  chromium().unavailable)`, so that a missing build skips it; `suiteBrowser`
  refuses a missing one with the same reason.
- **Run the device runner's own tests alone.** `scripts/agent-test.test.mjs`
  drives a real app on the web, so it needs the pinned Chromium or `CHROME`
  pointing at an installed Chrome, and one of its tests builds the app's web
  dist inside its 180 s limit: beside a `cargo build` or `cargo test` holding
  the Cargo lock, that build is killed at the limit and the test fails with
  `Received: null`, which is contention, not a fault (seen twice, 2026-10-28).
- **Name a need when the shell lacks what the test uses.**
  `chromium({ needs })` answers the full build (Chrome for Testing, run with
  `--headless=new`) for `gpu` (WebGPU and WebGL on the GPU: the shell has only
  SwiftShader, whose fallback adapter a GPU app takes and then draws wrong),
  `pdf` (the PDF viewer), `hevc`, `bfcache` (the shell restores no page from the
  back/forward cache) and `perf` (timings that should match a person's
  browser). The tree inspector at `chrome://accessibility/` uses the
  `accessibility` need. A web drive of an app with a GPU module asks for
  `gpu` itself (`webNeeds`).
- **A Playwright test takes `suiteBrowser()`.** It shares one browser in the
  process for each engine, build and set of launch options. `newPage` and
  `newContext` each make a browser context that belongs to the suite; `close`
  closes those, not the browser. A test that speaks CDP itself takes
  `cdpBrowser()` on the same terms: `page(url)` opens a target in the suite's
  context. Its browser quits after the test file, or before normal process
  exit outside Bun's test runner. A test about the browser process (it kills
  the browser, or needs a kept profile, a headed window or flags of its own)
  launches its own.
- **A persistent WebKit context takes `webkitHome(directory)` in its launch
  options** (`scripts/agent-launch.mjs`), with a directory the test removes:
  its profile is one. On macOS, Playwright's WebKit keeps part of a persistent
  context outside the profile it is given: origin-private files go to
  `~/Library/WebKit/org.webkit.Playwright`, which every such context of the
  user shares and nothing empties. The first time an origin is granted quota
  (a Cache Storage write is enough), WebKit adds up every file in that store
  on the one queue its storage runs on. Until that ends, `localStorage` blocks
  and a new page does not navigate: about 41 s on a Mac where tests had left
  53 GB there in 618,610 files and directories (2026-12-04). The options name
  the directory as WebKit's home (`CFFIXED_USER_HOME`), so its whole store is
  under it.
- **A test's Chromium lays out no scrollbar.** `cdpBrowser()` and the agent's
  web host pass `--hide-scrollbars` (`NO_SCROLLBARS`), as Playwright's headless
  launch does. A Mac draws its scrollbars over the content or, with a mouse
  attached, beside it, where each takes 15 px of its scroller's box; hidden,
  a page measures the same on both. A test that launches its own Chromium to
  measure a page passes the flag too. A test about scrollbars that take room
  gets them from `suiteBrowser('chromium', { args:
  ['--disable-features=OverlayScrollbar'], ignoreDefaultArgs: [NO_SCROLLBARS] })`.
- **Register a test per engine through `engineTests()`.** With `const
  engineTest = await engineTests()` (`scripts/coverage.mjs`),
  `engineTest[engine](name, fn)` (or `.each`) runs the test or, when that
  browser is not installed or does not launch, skips it. Bun prints only a
  count of skips, so the first skip of a kind in a process prints why, with
  who can fix it and how (`SKIP: missing firefox, so the tests that need it are
  skipped, …`), and each skipped test then prints `SKIP: <name> — missing
  firefox`. Under `EXACT_REQUIRED=1`, as
  the hourly lane runs, it fails instead. Finding out launches Firefox and
  WebKit once, as the file's `suiteBrowser()`, so name only the engines the
  file drives (`engineTests(['chromium', 'webkit'])`). A test that drives
  several engines in one setup loops over `await drivable([…])`, which leaves
  a missing one out the same way and runs the rest.
- **On macOS 27, Playwright's Firefox needs Mozilla's.** macOS lets only
  Mozilla's signed Firefox create `~/Library/Application Support/Firefox`, and
  Playwright's Firefox exits with "Could not find profile folder" while it is
  missing, so install Firefox from mozilla.org and open it once. The folder
  stays unreadable to other programs; Firefox 158 and later start without
  reading it ([bug 2069536](https://bugzilla.mozilla.org/show_bug.cgi?id=2069536)),
  after a wait of about 7 s per launch on an M5 Pro (2026-11-17).
- **Wait for the event, not for its first sign.** The shell is faster than the
  full build, so a test that reads a state while the browser still changes it
  fails there first. `document.fullscreenElement` is set before the
  display-mode media changes are sent; `fullscreenchange` comes after them.

## Windows: the NucBox

Windows's oracle and its consumers' drives run on the NucBox, a Windows
machine on the team's tailnet (LLP 1115.004 D13 names it). Below, `<host>` is
its name there and `<user>` your account on it. As recorded on 2026-10-23:

- **The machine.** Windows 11 Pro 25H2, build 26200, x64; an AMD Ryzen AI
  Max+ 395 with Radeon 8060S graphics. It has Rust's `x86_64-pc-windows-msvc`,
  Bun 1.4.2, and the .NET SDKs 9.0.313 and 10.0.203.
- **The display and input.** One display, a Samsung C49RG9x at 5120×1440, with
  no display scale or text scale set. It has no precision touchpad; D8 needs
  one added.
- **Reaching it.** `ssh -l "<user>" <host>`; the shell is PowerShell. `scp`
  refuses a space in `user@host`, so for an account name with one, name the
  user in a config file (`User "<user>"`) and pass it with `-F`. An SSH
  session has no GitHub credentials, so send commits as a bundle:
  `git bundle create`, copy it, then
  `git fetch <bundle> main:refs/remotes/origin/main` and `git merge --ff-only`.
- **SSH is not the desktop.** An SSH session sees one 1024×768 stand-in
  display (`WinDisc`), so a window it opens is never shown. Headless drives
  work (`bun scripts/agent.mjs windows --app shelf --storage <name> …`); a
  real window must open in the signed-in console session, as
  `host/windows/reference/draw.mjs` opens WinUI's, with a one-off scheduled
  task whose principal logs on interactively. WinUI launched from SSH exits
  with `0xC000027B` before its first frame.
- **The WinUI reference** pins Windows App SDK 1.8.260921001
  (`host/windows/reference/Reference.csproj` and its `packages.lock.json`) and
  builds with the .NET 9 SDK: `bun host/windows/reference/draw.mjs` draws each
  specimen of `specimens.json` in light and dark, at the display's 100%.
- **The drive's font.** The agent pins DejaVu Sans on Windows as on Linux
  (`scripts/agent-stdio.mjs`), so a drive draws the fixture font, not Segoe UI
  Variable. Set `EXACT_FONT` to a family to draw another, or to a name that
  is not installed (`EXACT_FONT=unpinned`) to draw the system's own. In
  PowerShell, `$env:EXACT_FONT = ""` removes the variable, and the pin
  returns.
- **Confirm focus independently when reports disagree.** Sky's focused-element
  field can remain on Excord's composer after Tab moves to a button. Windows SDK
  Inspect reports the button's UI Automation focus correctly, and Enter activates
  it. Check the visible focus, action and an independent accessibility client
  before changing the provider (`target/windows-chat-comparison/focus-inspect-qualification.json`).

## Pixels

- **Downsample and crop.** Compare at 1x or lower, cropped to the region the
  test is about. When higher resolution is needed, like for font rasterization
  and hairline borders, render them small or crop them.
- **Capture once.** Lay several cases out in one window, capture it once and
  crop each case so that we wait only once for the window server.

## Measuring to optimize tests

Record `uptime` with every wall time on a shared machine. Warm the exact command
first, repeat the key samples, and distinguish compilation from test runtime.
Measure the gate after an actual one-line edit in a dependency as well as with
nothing changed. Adding a fast test whose dependencies take a minute to compile
still breaks the gate's budget.

- **On Apple silicon, report retired instructions per completed app step.**
  Have the action increment a counter. At interactive QoS, warm the app,
  read its counter and its process's `proc_pid_rusage` field
  `ri_instructions`, then repeat both reads after the run. Divide the
  instruction delta by the counter delta. Record elapsed CPU time and load
  for interpreting timings. Take call stacks with `sample` in a separate run.
- Measure a visible window on its display link to capture the work of presenting
  each frame. Report an agent drive such as `clock +8000 real` (eight seconds)
  separately. It includes the driver's work inside the app process and can
  deliver several virtual steps before the window draws. Keep visibility, clock,
  task and counter text the same within each comparison. To isolate movement,
  keep the same views mounted at fixed positions in the control, subtract its
  instructions per step, then divide by the number of moving views. An empty
  scene as the control includes the cost of having those views mounted.
- **Measure with interactive QoS.** A process started by a background service
  (an agent's session, a launchd job without `ProcessType Interactive`) can run
  at background QoS, where the kernel coalesces timers: a 10 ms sleep takes
  60–90 ms and every wait inflates. Measure from a terminal or an interactive
  launchd job.
- **A test that touches the main bundle lists its executable's directory.**
  On macOS Foundation scans it (`CFBundleCopyBundleLocalizations`, in a
  URLSession startup stall), whatever the working directory. Cargo puts a test
  binary in its unit's `target/<profile>/build/<package>/<hash>/out/`. To rule
  the scan out, copy the test executable into an empty temporary directory and
  run that copy with the same filters and deadlines.
- **Gatekeeper scans each newly built binary when it first runs.** After a
  kernel edit, the scans added about 95–130% to the wall time of rebuilding
  and running ten packages' Rust tests. Adding the program that starts the
  test processes (a terminal, say) to System Settings → Privacy & Security →
  Developer Tools skips them.
- **Find the bottleneck first.** Time each binary and each test (`cargo test`
  binaries with `-Zunstable-options --report-time` under `RUSTC_BOOTSTRAP=1`;
  the XCTest per-case lines; `bun test`'s per-test times). A binary's wall time
  is at least its slowest test, and `cargo test`'s time is the sum over its
  binaries.
- **Sample a slow test before changing it.** `sample <pid>` shows whether the
  time is work, a lock, a timer or an idle wait. An idle wait is usually a
  missing notification, in the test or in the product.
- **Check the harness's own costs.** Xcode's Thread Performance Checker writes a
  symbolicated backtrace at every wait on a lower-priority thread, and its
  diagnostics collection can wait out a 600 s timeout; `build.mjs --test --ios`
  runs without both.

## Measuring the host's speed

- **Measure the release build with the feel probe.** `host/apple/feel/probe.mjs`
  with `measure <step>` times a transition and labels whose its late frames'
  time was (Exact's host, its runtime, the app's JS or modules, a platform
  framework); a SwiftUI twin of the screen, probed the same way, is the baseline
  (`host/apple/feel/README.md`).
- **Keep the work under accessibility's overrides.** A Time Profiler trace of a
  drive by the touch runner has accessibility on, and
  `-[UIApplicationAccessibility sendEvent:]` wraps every touch: an override that
  calls the same selector passes through, and the app's work is under it. Such a
  trace still shows where the time goes: drop only accessibility's own frames,
  and compare its absolute numbers only with runs that had accessibility on too.
  A Mac benchmark does not stand for iOS: measure on the simulator or a phone.
- **Hot paths do only the needed work.** A trace that names a host function
  and its cost is evidence enough to change that function. No unconditional
  `NSLog` or `print` (`caps` counts them); a class check before a protocol
  check, whose first test of a class searches every loaded conformance (Swift's
  runtime lookups under UIKit's or SwiftUI's own frames are the platform's); in
  a development build (`EXACT_INSPECT`, `EXACT_AGENT`), a private class looked
  up once, not by its name's string; the first responder found once per pass;
  a derived image kept across a resize and remade off the main thread.
- **Read why a speed-up was not taken before you try it.** A comment at the
  code may name the test that failed or the measurement that showed no gain.
  Do not land that change, or a narrower form of it, after a failed test until
  you know its cause, or after no gain until a measurement on the target shows
  one; a temporary change to find either is fine. Keep the named test passing.
