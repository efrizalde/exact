# Writing and optimizing tests

How to write, change and speed up a test in this repository so that it stays trustworthy and fast. The gate (`scripts/gate`) runs the units a change selects within 30 s, and the hourly lane runs the rest (`loop/README.md`).

## Principles

- **Tests must be reliable.** Prioritize reliability over speed, although both are important. Optimizing a test to run faster must keep or strengthen the semantic correctness of the test.
- **A test has been seen to fail.** Revert the fix, or seed the wrong rule the test guards, and watch the test fail before you trust it. A piece keeps such a seeded failure in the tree as a test, which its row in `pieces.toml` names as `seeded` (LLP 1177.010 W1).
- **Conscientiously identify the unit and the integrations.** Decide what a test covers: one function, one crate, a host over the engine, the whole app. Test behaviors at the lowest level that exhibits them. Test an integration between subcomponents only where the test is about that integration.
- **Combine semantically related checks** to reduce the number of setups.
- **Deduplicate.** Delete tests that truly check the same thing.
- **Delete vacuous tests, with care.** A test that asserts nothing about this repository's code (a check of Foundation's `Timer`, say) or truly tests nothing meaningful is unnecessary. Read it first: an assertion can hide in a helper.
- **No external I/O unless it is the point.** A subprocess, a network call, a real file or a nested build costs time and adds ways to fail. A test that needs a compiled fixture uses a binary the build has already made.
- **Keep coverage.** A randomized test, a fuzz loop or a stress test keeps its seeds and iteration counts. Change compiler optimization levels only for a whole test suite or when the test is about a specific optimization level.

## What runs

- **A changed path selects the units that name it.** A unit names the paths whose change selects it in `paths`, or its Cargo package in `package` (`loop/tables/units/`). For a unit to run when what its tests read changes, name what they read outside its package in its `paths`.
- **Run the units a change selects**, not the whole repository: `scripts/gate` does. Everything not blocking runs hourly, and a failure there is attributed to its commit.

## Waiting

For [remote Windows tests](llp/1197.001-reusing-ssh-for-windows-tests.research.md), run the wait on Windows. Share one SSH connection across the batch and copy the results together. Opening a connection on every poll can leave the test running when the next connection fails.

- **Wait on events rather than sleeping for a duration.** A fixed sleep is too long on a fast machine and too short on a slow one. Wait on:
  - Rust: a channel, a condition variable, a count to observe.
  - Swift: an expectation fulfilled by the callback, or a run-loop pass that returns once work has run: `RunLoop.main.run(mode: .default, before:)`. `RunLoop.main.run(until:)` waits out its whole slice; on a loaded Mac a 10 ms slice takes about 80 ms.
  - Browsers: an event, a promise, or virtual time.
- **Poll only when nothing notifies, and poll cheaply.** Every 50–100 ms, with a limit of tens of seconds that only stops hanging tests. A shorter interval can be considered for state that is cheap to read in the test's own process, when the poll significantly affects the test's speed. In a browser, `setTimeout(fn, 0)` is already throttled and coalesced: HTML clamps it to at least 4 ms once nested five deep, and browsers slow and batch the timers of a hidden page.
- **Check that something did not happen once the work it watches has ended** (a count of operations in flight reaching zero, a join), not after a delay.
- **Wait for the event, not for its first sign.** A faster environment fails a test that reads state while it is still changing. In a browser, `document.fullscreenElement` is set before the display-mode media changes are sent; `fullscreenchange` comes after them.
- **Keep waits simple.** A wait reads as one condition and one bound. If observing an event needs a new hook, the hook is small and read-only.

## Structure and isolation

- **Spread independent cases across the CPU cores.** When a test checks many generated inputs (random bit patterns fuzzed against a reference implementation, a corpus of documents), generate all the inputs first, in order, then check them on several threads (`std::thread::scope`). Generating first keeps the inputs the same however many threads check them. Independent fixtures each run on a thread of their own.
- **Each test sets up what it uses.** Do not rely on the order tests run in or on an earlier test or class: runners split, reorder and share processes differently from run to run. On macOS, `UserDefaults.standard` is one domain (`com.apple.dt.xctest.tool`) for every XCTest process, so a test that sets a key the code under test also writes gives that code a suite of its own.
- **A test puts back the process state it changes**, such as a cached application lifecycle state: a test that posts `UIApplication.didEnterBackgroundNotification` posts `willEnterForegroundNotification` as it ends.
- **Helpers are simple and correct under sharing.** A helper shared by tests or threads holds no mutable state, or holds it behind one obvious rule (a queue index read and advanced with no `await` between, a value drawn before the threads start). A browser shared by a file's tests gives each test a context of its own.
- **Build once, outside the test, where you can.** Compile a fixture with a binary the build step already made, run directly; not `cargo run --release`, and not a `cargo run` per fixture.
- **Bun: a file that mocks a module runs in a global of its own.** `mock.module` replaces a module for the whole process and does not relink a module already loaded, so files that mock or import the same module break each other in one process, and a mock that does not take can leave a test spinning on the real module past any timeout. Run such files with `bun test --isolate` (a fresh global and module registry per file) or `--parallel`, which implies it.
- **Cargo: a package without tests sets `test = false` and `bench = false`** on its library and each binary target, so `cargo test --tests` and `cargo build --all-targets` build no empty test binary for it. Remove both when adding its first test.
- **XCTest keeps every test case, and any window it holds, until the process exits**, and a hidden iOS window stays in its scene, where UIKit still lays it out. Take a test's windows out of their scene as it ends. Guard platform-specific assertions with `#if os(...)`: a run includes every test compiled for its destination.
- **Mac-wide state is serial.** Tests that use the general pasteboard, app activation, the mouse location or a screen capture share one process and run one after another. A window's key status and first responder belong to its own process and need nothing. A test that opens a menu that tracks runs alone: beside another test process, its menu can close before the test reads it.

## UI tests

- **Programmatic input over gestures.** Typing text and programmatic presses are fast and exact. Use a gesture (a real touch, a drag, a swipe) when the gesture is what the test is about.
- **Observe the UI instead of waiting for it.** XCUITest's `waitForExistence(timeout:)` and its non-existence counterpart poll with a delay of about a second. Query the app's state (its view tree, an accessibility read) for the condition instead.
- **A settled UI is a condition.** After a transition or an animation, wait for the condition the product itself uses, not a hardcoded sleep.
- **Test motion by what a viewer sees.** Sample the laid-out boxes under the page's or app's clock, not keyframes or animation names, which a correct rewrite changes.
- **Safe-area tests fill the screen.** Size a UIKit test window to its screen's bounds. A fixed phone size may stop above another simulator's home indicator and correctly receive no bottom inset.

## Pixels

- **Downsample and crop.** Compare at 1x or lower, cropped to the region the test is about. When higher resolution is needed, like for font rasterization and hairline borders, render them small or crop them.
- **Capture once.** Lay several cases out in one window, capture it once and crop each case, so the test waits for the window server only once.

## Measuring to optimize tests

Record `uptime` with every wall time on a shared machine. Warm the exact command first, repeat the key samples, and distinguish compilation from test runtime. Measure after a one-line edit in a dependency as well as with nothing changed: a fast test whose dependencies take a minute to compile still breaks the gate's budget. `scripts/gate measure` records a blocking unit's readings (`loop/README.md`).

- **Find the bottleneck first.** Time each binary and each test (`cargo test` binaries with `-Zunstable-options --report-time` under `RUSTC_BOOTSTRAP=1`; the XCTest per-case lines; `bun test`'s per-test times). A binary's wall time is at least its slowest test, and `cargo test`'s time is the sum over its binaries.
- **Sample a slow test before changing it.** `sample <pid>` shows whether the time is work, a lock, a timer or an idle wait. An idle wait is usually a missing notification, in the test or in the product.
- **On Apple silicon, report retired instructions per completed step.** Have the action increment a counter. Warm up, read the counter and the process's `proc_pid_rusage` field `ri_instructions`, run, read both again, and divide the instruction delta by the counter delta. Record elapsed CPU time and load to interpret timings, and take call stacks with `sample` in a separate run. Measure a visible window on its display link to include the work of presenting each frame.
- **Measure with interactive QoS.** A process started by a background service (an agent's session, a launchd job without `ProcessType Interactive`) can run at background QoS, where the kernel coalesces timers: a 10 ms sleep takes 60–90 ms and every wait inflates. Measure from a terminal or an interactive launchd job.
- **A test that touches the main bundle lists its executable's directory.** On macOS Foundation scans it, whatever the working directory, so thousands of stale files beside a test binary cost seconds of system time per test process. To rule the scan out, copy the test executable into an empty temporary directory and run that copy.
- **Gatekeeper scans each newly built binary when it first runs.** On one Rust workspace the scans added about 95–130% to the wall time of rebuilding and running ten packages' tests. Adding the program that starts the test processes (a terminal, say) to System Settings → Privacy & Security → Developer Tools skips them.
- **Check the harness's own costs.** Xcode's Thread Performance Checker writes a symbolicated backtrace at every wait on a lower-priority thread, and its diagnostics collection can wait out a 600 s timeout; run tests without both.
- **A Time Profiler trace of a touch-driven run has accessibility on**, and `-[UIApplicationAccessibility sendEvent:]` wraps every touch, so the app's work appears under it. Drop only accessibility's own frames, and compare absolute numbers only with runs that also had accessibility on. A Mac benchmark does not stand for iOS: measure on the simulator or a phone.
- **Read why a speed-up was not taken before you try it.** A comment at the code may name the test that failed or the measurement that showed no gain. Do not land that change, or a narrower form of it, after a failed test until you know its cause, or after no gain until a measurement on the target shows one.
