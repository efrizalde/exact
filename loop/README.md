# Repository loop

The `exact-loop` library is the gate, the revision checks, the merge queue and
the hourly lane (LLP 1172.025 B1 to B5). `scripts/gate`, `scripts/queue` and
`scripts/hourly` build it through Cargo and run one operation. Build diagnostics
go to stderr; stdout is one JSON verdict. No app links this crate.

```sh
scripts/gate                       # what this change selects, within 30 s
scripts/gate --all --budget-ms 3600000
scripts/gate selections             # all declared prefixes, units and processor sums
scripts/gate selections --margin-ms 24000
scripts/gate measure loop-blocking-table-checks --check
scripts/gate check --range main..HEAD --summary
scripts/queue check lane/loop --message-file target/submission-message.txt
scripts/queue submit lane/loop --message-file target/submission-message.txt
scripts/hourly                     # the hourly tier; --tier daily or --tier all
cargo test -p exact-loop --no-fail-fast
```

## Units

A unit is a shell command. The gate runs it with `sh -c` from the repository
root, in the working tree, with the caller's environment and the ordinary
`target/`. It runs the declared command unchanged. Plain Cargo tests have the separate
build step described below.

Each `loop/tables/units/<name>.toml` declares one unit. Keep the name when
the check changes. Names match `[a-z][a-z0-9]*(-[a-z0-9]+)*`, with `all`
reserved and `default:<package>` generated for unnamed packages. The gate
loads files in name order and refuses subdirectories and repeated
package, preparation and check combinations. Keep `prepare`, `check`,
`measured_ms`, `budget_ms` and `readings_ms` together without blank lines,
omitting fields the unit does not use. `measure` writes its readings into
that block. The queue refuses a merged block that neither parent declared.
Leave blank lines between independent fields. Copy records
still declare units in tables with a `check` in `copied/*.toml`.
Shared settings stay in `loop/tables/units.toml`.

The gate reads these keys:

- `check`: the command.
- `gate`: required. `true` blocks; `false` runs hourly.
- `daily`: `true` moves a `gate = false` row from the hourly tier to the daily
  tier. A blocking row refuses it. A daily row may read an hourly publisher's
  cache, and the daily run then runs that publisher too; an hourly row reading
  a daily publisher's cache is refused. A `defects-<platform>` runner with an
  active row stays hourly: the defects census refuses `daily` on it. The runner
  runs each candidate unit whole, so a candidate's own row may be daily.
- `platform`: hourly assignment. An omitted field keeps a row on macOS.
  `"macos"` marks a row that cannot move. Only `"linux"` assigns a row to Linux.
  Before moving a row, pass a Linux census, verify that every test it selects
  is compiled and enabled on Linux, and check that it has no WebKit leg. A row on Linux that declares
  `quiet`, `budget_ms` or `measured_ms` needs a positive `linux_budget_ms`,
  and a row holding `simulator`, declaring `simulator_slots`, or holding,
  reading or publishing a `cache:apple-*` cache is refused on Linux.
  A publisher and all its readers must run on the same platform. Blocking
  selection still uses the gate's own rules.
- `paths`: path prefixes whose change selects the unit; `"."` is every path.
- `package`: a local Cargo package whose directory selects the unit. A path
  belongs to the package whose directory contains it most closely.
- `block_on_dependency_change`: also select the unit when a package in its
  package's dependency closure changes.
- `prepare`: a command run before `check`. A preparation containing a recognized
  Cargo build or test runs unchanged under the build allowance; other preparation
  charges the unit. The complete command is one preparation action. A blocking
  declaration may use a read-only probe here. Prepare binaries, Wasm and fixtures
  in an hourly unit.
- `measured_ms`: required on blocking rows, the largest of five process-tree user
  plus system time readings on the shared machine, excluding Cargo preparation.
- `readings_ms`: the five readings written by `measure` into a unit file.
  Their maximum must equal `measured_ms`. Historical scalar measurements
  with no matching readings keep their recorded value.
- `budget_ms`: required on blocking rows, twice `measured_ms`, rounded up to
  100 ms, within 1..60000. Identical prepare/check
  commands have identical measurements and budgets.
- `max_format_files`: hourly `cargo fmt --all -- --check` only; count distinct files
  with formatting diffs, accept shrinkage and refuse growth or execution errors.
- `whole_tables`: the table validator reads complete control tables, including all rows.
- `reason`: prose.
- `requires`: hourly-only prerequisite commands, each run unchanged with `sh -c`
  in the tree and the caller's environment. Exit 0 means present; every other
  exit reports the command and its output as an absent requirement. Use
  `command -v lake` for a program, `test -f path` for a file, and test the same
  environment variable or path that `check` resolves.
- `unavailable_exit`: an hourly-only nonzero shell exit code (1 to 255). A
  prepare or check returning that code is skipped, with its output as the reason;
  other nonzero exits fail. A timeout always fails. Blocking units refuse both
  keys; their prerequisites must be available everywhere.
- `awaited`: hourly-only, `{ reason = "...", until = "..." }`, both nonempty:
  the row is red for the recorded reason until the named event. An optional
  `diagnostic` requires that exact output line from the failed check. Preparation,
  build and timeout failures then stay failed. Blocking rows refuse `awaited`.

Other keys of a copy table are measurements the gate does not read. A table
with `check` and no `gate`, or any unit with neither `paths` nor `package`,
is refused by its identity. Unit files refuse unknown keys. For a workspace
package that no unit names, run `scripts/gate measure default:<name> --check`
to measure `cargo test -p <name>`. Declare a row for the package with those
readings or assign the suite hourly. The record is the tier. A slow suite
can have a blocking subset declared in its own row.

The paths of every unit naming a package are that package's declared inputs:
they select all of its units. A package with a build script must declare them
(its outside inputs, or `"."`). A Rust file whose `#[path]`, `include!`,
`include_str!` or `include_bytes!` reaches outside its package must have the
target declared the same way, including includes written across lines. Both are revision-check findings
(`undeclared-input`).

`[settings].selection_margin_ms` holds ordinary selections below a declared margin,
within the unchanged 30000 ms ceiling. The 29500 ms margin leaves 500 ms of headroom.
`gate selections` prints every declared package and non-control path prefix,
sorted by decreasing command-deduplicated measured processor time, with its rows.
An optional `--margin-ms` probes another margin without changing the table. The
same calculation checks the table, including copied declaration rows. The loop
uses the ordinary margin. Workspace controls and undeclared paths still report
their wide cost.
`measure` records `uptime` before each of its five readings as `load_before`.

Unit discovery and `gate check` check every blocking declaration, including
copy records and package defaults. A check uses literal debug `cargo test`
arguments, `bun test` naming test files in the tree (a relative path with a `/`,
no `..` part and a `.test`, `_test`, `.spec` or `_spec` script name, never a
directory, that resolves to a file in the checkout; the row's inputs cover it as
written and as resolved) with listed options, or a command in `BLOCKING_SCRIPTS`
with a reason. Join checks with
`&&`. Numeric `CARGO_BUILD_JOBS` and `CARGO_INCREMENTAL` are the assignment
prefixes. Blocking preparation uses a read-only probe.

The gate resolves Cargo from the pinned toolchain before discovery and puts its
binary directory first for blocking execution. Compiler and rustdoc flag,
profile, wrapper, target runner and build target overrides, terminal settings
(`CARGO_TERM_*`) and `RUST_TEST_NOCAPTURE` from the caller are removed before a
blocking check runs. Cargo's configuration files outside the tree's inputs
(`.cargo/config.toml` or `.cargo/config` in the checkout and each ancestor, and
in `$CARGO_HOME`, and each file their `include` entries name, followed through
nested includes and read once each) are one of the receipt's tools, so a run under
one caller configuration is never reused under another. The gate reads their
digest again after each run and records no pass if it changed.

Completion evidence reads a command as the game-row admission does: steps split
at `&&`, `||`, `;` and `|`, and a `sh -c` script read as its own steps. Cargo's
run headers (`Running unittests …`, `Running tests/…`, `Doc-tests …`) assign
each test summary to its harness; the target's kind and name come from the Cargo
metadata of the workspace the step's `--manifest-path` selects (the root's without
one, and the game and GPU workspaces', read at discovery when a blocking row names
one) for the header's source and executable, and, for a manifest outside those,
from Cargo's default paths and its `examples/` directory. The hourly runner
prints the same header before each test executable it runs directly. Each
harness the command names (`--test NAME`, `--lib`, `--bin NAME`, `--doc`,
`--example NAME`, also written `--test=NAME`) needs its own passing test, with
or without a filter; a harness selected only by default or by `--tests` may
match nothing. Each `--exact` name needs a passing result, and each substring
filter needs a matching passing result. A check with no filter that selects
harnesses, or passes `--skip` or `--ignored`, needs a pass. A harness run's
summary is its last `test result:` line, so a line a test prints does not stand
for it, and under `--nocapture` a test's `ok` may follow its own output. A harness
run lasts from its header to the next, so a `running N tests` line a test prints
stays in it; only before any header (a quiet run) does such a line after a summary
begin another run. A failed
harness, or a zero-pass harness with a matching ignored test, refuses any form.
`--no-run` is compile-only. Each blocking Bun invocation, from its
`bun test v<version> (<build>)` header to the next, needs a positive pass count in
its own summary, the count lines before its last `Ran <n> tests across` line. Reused receipts for these checks must record completion under these rules.
`measure` reads a command shared by an hourly and a blocking row under the
blocking environment and rules, since the blocking row receives the readings.

The blocking measurement limit is 3,500 ms. Declared rows confined to
`game/` and `gpu/` await a separate gate. Scope includes declared paths, the
row's package, and the manifests and packages selected by its commands. Five
shared controls are omitted from the path test (`Cargo.lock`, `rust-toolchain`,
`rust-toolchain.toml`, `package.json`, and `bun.lock`). Only a missing
`game/Cargo.toml` or `gpu/Cargo.toml` leaves its workspace out; a manifest that
`cargo metadata` cannot read, or a stopped helper, refuses discovery.

Revision checks price the real table on every change. Operation formatting,
owner coverage, unmoved-main receipt reuse, the queue's verified-tree,
second-writer and expired-lease refusals, and the receipt compatibility guard
block.
The larger loop correctness partitions, source-wide tool audit, schedule
validation and scaled work checks run hourly. The full scene and native
navigation suites, prepared publication and CLI checks, and optimized suites
also run hourly. The existing per-package debug checks retain their declared tiers.

## Selection

Changed files are the working tree against `--base` (default `main`): edits,
deletions and untracked unignored files. A unit is selected when a changed
path is under one of its paths or in its package. Selection and receipt keys
use the same reading in `Units::reads`:

- `loop/tables/units/<name>.toml`: its declaring file and any unit that names it in `paths`. Table validators and units declaring `loop/tables/units` read every unit file.
- `loop/tables/units.toml`: shared settings.
- `copied/*.toml`: the rows declaring that unit; comments are unread.
- Root `Cargo.toml`: globals (profiles, patches, resolver and workspace lints),
  its own packages' membership and workspace dependency entries used by their
  closure. Globbed membership conservatively reads the entire manifest.
- `Cargo.lock`: its packages' resolved dependency closure, in both resolutions;
  an unreadable resolution selects everything.
- `pieces.toml` and `owners.toml`: explicit declared readers, excluding `"."`.
- A change to the timing record or replay ceilings selects the revision timing
  audit and only the units with the exact changed path in `paths`.

Table validators declare `whole_tables = true` and read every table in full.
The loop policy assertions keep their blocking tier in the separate table command.
Control-file budgets are reported by their selected rows; the per-path distribution
covers package directories and non-control path prefixes.
A global setting change selects every unit and invalidates every receipt.
`--all`, toolchain, `.cargo/`, script, JS runtime control and other loop-table
changes select everything. An unknown nonprose path also selects everything.
Prose is `*.md` or an owner row with `prose = true`; `"."` declares no reader for
this fallback. Hourly runs every unit without receipts, catching wrong narrowing.

Selected `gate = false` units, and units of packages that depend on a changed
package without `block_on_dependency_change`, are listed in the verdict's
`hourly` and not run.

## Execution and receipts

A failed gate writes its verdict under the cache's `failed-qualifications/`.
The JSON `record` field and the final stderr line give a cache-relative locator
for both direct and integrated runs. The verdict replaces absolute path tokens
with `<path>`. The cache keeps the eight newest failed records.

Selected units run one at a time, cheapest first by declared `measured_ms`.
A unit passes when `prepare` and `check` each exit 0 within the hard bounds.
A processor reading over `budget_ms` or three times the declared measurement
is recorded in `budget_misses` without failing the unit. Each row gives `unit`,
`observed_ms`, `measured_ms`, `budget_ms` and `deps_files`, the entry count of
the fullest dependency directory after the reading. On Linux even a hard
processor overrun is a miss. On a Mac a successful check that takes more than
ten times `measured_ms` and more than 5 s of processor time gets one confirmation
after the other units finish. The miss records the confirmation's processor time
and dependency count. If the second reading exceeds the hard processor bound,
the refusal names both readings. A pass on confirmation earns the same receipt
as a first pass. More than three first overruns produce a machine-load diagnostic
and each still needs its own confirmation.

With U distinct commands to execute and R first hard processor overruns, the
gate executes at most U + R attempts, including at most one repeat of each
overrunning command. Confirmations share the remaining run allowance, charge
up to 120 s of test wall time each, and draw any preparation from the remaining
shared build allowance. Both hosts enforce the wall limit, the run deadline and
the command's exit status on every attempt. Separately charged
Cargo preparation retains its build allowance and sets `build_budget_exceeded`
when a build overruns it. A natural compiler failure reports its compile diagnostic.
Prepare/check execution shares
the unit's 120 s wall limit. Later units still run within the whole-run allowance. The table check prices every declared package and non-package path through the
blocking selection projection. It refuses selections over the declared margin
and names the path, sum and commands. A blocking row every path selects (by `"."`, a package input or
a dependency) is paid by every change, so it may measure at most 3000 ms, a
tenth of that bound; past it the check names the row, to be declared hourly
with a blocking subset.
Its JSON reports the largest five, median, path count and wide cost.
Control files the lock rule cannot narrow and paths with no declared reader widen
to every blocking unit; their wide cost is reported but is outside this bound.
Each copied declaration bounds the commands reading its projection, including
ancestor copy rows and whole-table validators. Owners and pieces are control
tables, priced by their selected readers rather than a package-path bound.
Unit readings use `wait4`'s user plus system time for the reaped process tree.
For a Cargo test this includes Cargo's work before and between test binaries
and any doctests. The derived `--no-run` preparation has a separate charge.
Sleep and waits also consume the whole-run wall allowance.
A wall-bound refusal includes the tail of the command's output. Its processor
figure excludes children still running at the bound.

`scripts/gate measure <row id>...` runs each requested command five times,
without receipts, and writes the largest reading to `measured_ms` and twice
that value, rounded up to 100 ms, to `budget_ms`. The minimum budget is 100 ms.
A row id is its displayed `file#table[index]` location. Identical declared
commands share five readings and receive identical values. `--check` prints the
values it would write without changing a file. Existing whitespace, comments,
and every other value are preserved. Missing budget fields are inserted, so a
new row is measured with one command. Any failed check prevents every write.
`scripts/gate --all --remeasure all --budget-ms 3600000` ignores receipts for a
qualification run without writing measurements; a package or row id can replace
`all` to ignore just those receipts.
Budgets and tiers stay fixed when `--budget-ms` changes the whole-run allowance. The test budget is 30 s
of prepare and check commands; `--budget-ms` sets it for measurement. Discovery,
Cargo metadata, revision checks and tree verification are gate overhead, reported
in `overhead_seconds`. Discovery uses the requested run allowance with a 30 s floor
and a five-minute cap. The discovery figure includes
Cargo metadata; its separate figure identifies that share. Before any build or check,
`prepare` runs once under its build or test allowance. A preparation reaching the test
allowance fails its unit immediately; no build or check starts afterward.
Pruning an oversized dependency directory and sweeping the private index
wait for their locks only within the first 30 seconds of discovery. A pruning
refusal names the lock in `skipped` and the selected units still run.
Before a plain `cargo test …` check, the gate runs its Cargo arguments with
`--no-run` appended, omitting `--` and the test harness arguments. For example,
`cargo test -p exact-loop -- --nocapture` builds with
`cargo test -p exact-loop --no-run`, then tests with the original command. A
Cargo build check runs once, unchanged, under the build allowance. A chain of
recognized Cargo commands joined by ` && ` prepares each in order before the
original check runs. This derives only preparation; declared commands run unchanged.
Derivation accepts letters, digits, spaces, tabs and `_ - . / : = , +`; quoting,
substitutions, redirections, other shell operators, newlines and mixed commands
refuse derivation. Tests with `--no-run`, `--help`, `-h` or `--list` refuse
derivation because adding `--no-run` is inappropriate. A `--doc` test prepares
with `--no-run` in place of `--doc`, which builds the library and
dev-dependencies its examples link. `--no-run` does not compile doctests. Executable documentation examples in the
plan and Markdown packages have separate `--doc` rows; their other rows use
`--tests`. Each doctest row measures its compilation and execution together,
so no test-harness measurement silently includes documentation compilation.

### The build directory

Compilers list the entries in their `-L dependency` directory, including
files they never open. Before a run, the gate, measure and hourly remove
dependency directories above the `BUILD_FILES` limit under Cargo's build lock.
Build preparation restores the objects selected commands link. The ignored
`unread_dependency_files_leave_a_doctest_verdict_unchanged` test adds 200,000
unread files to a twenty-example doctest fixture. Keeping those files trips
the hard bound, and pruning restores the passing verdict.

A failed
build reports its command and output and does not start its test. Builds share a total 20-minute bound (`--build-budget-ms`),
and charge only the build budget. At the budget the gate stops and reaps the
running command's process group. The `budget-exceeded` reason names the build
budget, elapsed build time and unit, and reports that its test result is unavailable.
`not_started` lists what did not run. An exhausted shared build budget fails
the unit that needs it; later units are listed and final tree verification still
runs. Helper commands, including discovery and revision checks, use the overhead deadline.
Each verification tree read and the qualification's HEAD check start with a fresh
discovery allowance, so a verified earlier pass still earns its receipt.
An interrupt, termination or executor error stops scheduling. The active unit's
failure retains the error, including its `interrupted` prefix, and `not_started`
lists the remaining units with that reason. Gate and hourly share executor-result
handling: only `budget-exceeded` errors become timed-out command outputs. The
recorded process group is stopped and reaped before the executor returns. Descriptor exhaustion
before the first launch records an unstarted unit and no run. After a build
has run, the gate retains its charge and names the unstarted test step.

The tree's identity is the Git tree of the working tree, built through a
private copy of its index, including untracked unignored files and tracked
ignored files. Ignored untracked files at or beneath a blocking row's declared
input paths, including paths inherited through its packages, enter the receipt
snapshot and verification. Each unit keys the captured inputs its reader set
covers. The `"."` selector alone covers the ordinary Git tree. Every stat field,
including ctime and mtime nanoseconds, is compared
before trusting a recorded object id. A stat
mismatch removes that entry from the private index before adding its working
bytes; restored mtimes and weak Git stat settings cannot hide edits. The private
index persists through this gate's verification reads, so unchanged dirty inputs
are not hashed again. The private indexes live in `exact3-indexes/` in Git's
worktree metadata directory. A handled interrupt removes the run's directory.
The next discovery sweeps abandoned directories and preserves every live lock.
The snapshot never changes the ordinary index's staged entries. Before any
unit runs, sparse checkouts and assume-unchanged or skip-worktree flags are
refused with the commands that clear them; an unmerged index is refused.
The gate verifies the working tree, ordinary index tree and declared ignored
inputs after every unit. A change fails as `tree-changed`, names the files and
stops starting units. The rest are `not_started`. Receipts earned before that
unit remain valid for their original tree. The tree is read again before the
verdict, including runs that reuse every unit or select none. Output written
during the gate must use an ignored path outside every blocking row's declared
inputs.

A receipt keys the sorted paths, worktree and index blob ids and modes (or
absent markers) of the unit's declared
inputs, its package and blocking dependency closure, its copy source, and every
workspace control file and undeclared non-prose input, together with `prepare`,
`check`, the unit budget, `rustc -V`, `bun --version`, OS name and version, architecture and, on
macOS, both lines of `xcodebuild -version` or `absent`, and the digest of the
caller's Cargo configuration files; `"."` includes the whole tree.
The gate's key component is the compatibility version `unit-inputs-v21`.
The blocking compatibility check fingerprints the named key, projection,
command execution, admission, limit, completion evidence and blocking
environment source items. Bump the version and
record the new digest when a passing receipt changes meaning. Restate the
digest when the guarded source changes and the behaviour holds. The executable's build identity and checkout and build
directory paths are absent from the key. Revision checks use their own
implementation identity and cache.
OS version comes from `sw_vers -productVersion` on macOS and `uname -r` elsewhere.
It is written immediately after a complete clean pass with the working tree and
index unchanged, and reused across worktrees when those inputs are identical.
A receipts directory copied between machines is reused only when the input bytes
and every listed tool match.
An all-reuse run also skips the build-directory scan and cleanup.
Hourly always executes commands without receipts, so it can catch undeclared reads.
Run the gate where you built, then submit: the queue reuses what passed;
receipts live under `$HOME/.cache/exact3/gate`
(`EXACT3_GATE_CACHE` or `--cache`).
On a passing gate with a committed worktree and index, the cache remembers the
qualification's unit keys and one set of tool digests by submitted revision. The queue reports a
`re-run: <component>` reason beside the qualification and integration key
digests for each unit it executes. A tool change names the probes whose digests
differ. Probe output and literal commands are kept out of passing receipts and
key reports. Missing qualifications and missing receipts are reported separately.
Read and write errors in qualification inputs and unavailable history are
diagnostics. The history read has a one-second allowance per submission. The
receipt store and the queue's landing record remain required.

A direct gate reports revision checks and units independently. An integrated
run can mark units as not run when admission, discovery or revision checks
refuse. The verdict carries `passed_units` (run or reused), `failures`,
`not_started`, `hourly`, `skipped`, the changed paths, the tree id and the check report.
`unit_times` reports charged processor `measured_ms` and actual build and test seconds for each attempt, including
failures. `cost` totals build seconds, test seconds (charged preparation and checks only),
commands run and unit rows reused; reused receipts cost no command time.
`wall_ms` includes commands and overhead.

### Receipt lookup work

With receipts and revision results present, let T be tracked files, C working
files whose full stat identity changed, U selected units, and I their declared
inputs. One listing per distinct Git tree supplies object ids; those ids are
shared by receipt and revision readers. Content hashing covers C, not T, and an
unchanged input is hashed at most once per invocation. A row's key differs from
a fresh checkout when it lacks the row's declared ignored inputs. Lockfile graphs
are parsed once, unchanged control identities skip projection, and each unit visits its own input prefixes.
Revision scans reuse unchanged file conclusions by path, object id and checker
configuration. Rust include checks have the same cache rule. Initial cache
population and a changed checker or declaration graph require fresh scans.

`receipt_lookup_work_is_bounded_by_change` fixes C=1, eight changed bytes and U=2
at 32 and 512 retained files (44 and 524 files in the whole fixture). Its predeclared bounds are C+8 source content reads,
eight content bytes hashed, three object-id listings, forty Git subprocesses and
two revision-file visits. All five counts must also be equal at both sizes. The
retained seed materializes and visits every input and is refused by the same
bounds. `work_counts` accompanies phase times in development verdicts and queue
records; release builds omit counters. Counts cover the gate's snapshot, input
inventory, receipt helpers and revision scans, excluding unit commands and tool
or Cargo internals. Metadata traversal of T remains in Git listings and stat
validation; the bound concerns source content and revision work, not those
necessary metadata listings. Discovery must leave Cargo.lock unchanged; a rewrite
is refused with a command to regenerate and commit it before qualification.

## Revision checks

`checks::check(&CheckOptions) -> Result<CheckReport, String>` checks every text
file, independent of the selected units. It reports file, line, category, fix
and reproducer, plus counts by category and top-level directory. It never
includes matched text. `--summary` omits individual locations.

The gate shares the format rule's diff read to refuse added conflict-marker lines
in any text file. A file must add both `<<<<<<< ` and `>>>>>>> ` lines; then
those lines, `||||||| ` lines and exact `=======` lines are refused with their
new line numbers and a fix. Binary diffs and old lines are skipped. A lone setext
underline passes; intentional marker examples are quoted or indented, including
test fixtures. There is no path exemption.

The source cap is 1,500 lines. Source extensions and executable script shebangs
are recognized. The privacy built-ins detect token-initial, case-sensitive
filesystem home paths, email outside URL authorities and reserved example
domains, issue references and dated personal or decision attributions.
Internal hosts are built in: names ending in `.internal`, `.corp`, `.lan`,
`.local` or `.ts.net`, and RFC 1918 private addresses. Localhost and loopback
addresses pass. People, frameworks and private design citations come from the
external deny-list. In a final commit trailer block, only the name and address
of a valid `Co-Authored-By: <name> <address>` identity are exempt; the rest of
that line and every other trailer are scanned.
`loop/tables/privacy-exemptions.toml` declares intended fixture shapes by file
or directory, category, optional line regex and reason. Each row reports its
exempted line count; a row matching no finding fails as `unused-exemption` at
its own header line. The site’s public product labels, icon names and
protocol literals use anchored patterns for the named file. If a local
checkout lacks the external list, it checks for stale rows only in categories
it can scan. The queue requires all categories and checks every row.

The external deny-list uses category, tab, Rust regex, one rule per line,
matched case-insensitively, with hash-prefixed comments. `EXACT3_PRIVACY_DENY`,
`--deny`, or `$HOME/.config/exact3/privacy-deny.txt` selects it. A missing list
reports its categories as unchecked; the queue refuses them. Regex errors never
echo private expressions. File scans are cached by content, checker
implementation, deny-list bytes and exemption table.

Only legal notices anchored after an optional comment marker are exempt, and
only from person and email categories, under `vendor/` or in files named
`LICENSE*`, `NOTICE*`, `COPYING*` or `AUTHORS*`. Known binary extensions are
counted by directory as unchecked; an unknown file containing NUL is a finding.

`loop/tables/revision.toml` declares P15 generators by name, argv and outputs;
each runs in a private snapshot and its output is compared with that working-tree
snapshot. The list is empty. Ownership coverage is checked for every file when
`owners.toml` is present.

## Queue

`queue::submit(&SubmitOptions) -> QueueVerdict` takes a branch, an owner and a
squash message; the wrapper infers the owner from `lane/<owner>`. A 22-minute lease in
Git's common directory covers the build and test bounds and serializes submissions; a live lock cannot be stolen.
A checked-out `main` refuses.
On the landing machine, invoke the queue from a detached checkout of current
`main` so the compiled gate uses its landing policy.

`queue check` previews the refusals the invoking checkout's queue can decide
at the main and branch tips it observes. Give it the squash message to preview
that message, or omit it to use the branch tip's message. It reports independent
ownership, merge, message and revision findings in one verdict. A refusal during
admission or revision checks stops unit execution. The verdict says why under
`gate.not_run`, or under `gate_not_run` when integration could not start.
The preview retries removal of its temporary worktree once. If removal still
fails, the verdict reports the leftover worktree under `cleanup`. The exit
status follows `passed`. The preview can write file and revision check
cache entries, passing unit receipts and Git objects that can stay
unreferenced after cleanup. Submission reuses receipts for identical unit
inputs. Submission alone takes the queue lease and can publish a landing
qualification record and advance main.

`queue check --admission` runs admission and the gate's static revision checks
on the integrated tree. It reports `"admission only"` in `gate.not_run`. The
exit status and `passed` reflect those checks. Unit and generator commands
wait for qualification, and the preview writes no unit receipts. When there is
a qualification for the same base and tree, the preview displays its recorded
processor confirmations and stale readings in `budget_misses`. Queue
qualification preserves those readings when it reuses their receipts. Previews
and submissions with commands to run print a line on stderr for each declared
unit whose processor reading exceeds three times its declared figure, with
the command to measure that unit again. A landing that reuses every receipt
keeps those readings in its verdict and prints the landing line alone.
Run each step from the branch's warm checkout with current
`main` merged in.

```sh
scripts/queue check "$branch" --owner "$owner" --message-file "$message" --admission &&
scripts/gate --base main --budget-ms 3600000 &&
scripts/queue submit "$branch" --owner "$owner" --message-file "$message"
```

Completed unit receipts and revision check entries survive cancellation.
Cancellation during the gate follows the preview's worktree cleanup path or
releases the submission lease and can leave the detached persistent
integration worktree and Git objects. Landing qualifications and ref updates
require acceptance at publication.

The queue authorizes the changes from main to the merged tree. Main's
`owners.toml` governs the shared tables and ordinary paths.
Its `[[shared]]` list declares each shared file, array and identifying key.
A piece, owner or copy row uses its path; a unit uses its package's directory,
or its first declared path. Package names resolve from tracked manifests read
with `git show`. Unit rows use the manifests and owners from main on the old
side and from the merged tree on the new side. A malformed manifest is reported
alongside permissions resolved from the other manifests. Missing or ambiguous
packages refuse authorization by row, including when an override is supplied. The caller's manifests cannot authorize a row.
Each changed or removed row is authorized against
the longest owning prefix, and `authorized_rows` names that owner row.
Surviving rows keep their order. Changes outside rows and reordering require
the file's owner. The schema preflight reports parser diagnostics from unit
tables, copy records and revision check tables. A deliberate extension of
those schemas needs the parser to land first. The schema preflight excludes
`pieces.toml`, which has separate ownership, union and growth checks. A
whitespace separator changed beside an
added, removed or edited row belongs to that row; a standalone whitespace change
requires its existing row's owner. A piece's ceiling and its explaining
comment belong to its row. Copy records admit measurement keys and nested
verification rows. `--owner-override REASON` records exceptions and their rows, including paths
without an owner when the submission adds their first ownership declaration.
The queue merges main and the
submission with `git merge-tree --write-tree`, and commits the merged tree
once, with main as its only parent and with the
operator's Git identity. A conflict bounces with its paths.
`checks_not_run` lists the checks that await a resolved tree. The integration
worktree persists under the cache,
one per repository, so its build state stays warm; each submission checks out
the merged candidate once. The queue and gate built by the invoking checkout
judge the integrated tree. Both verbs scan the squash message and, when they
reach the source scan, the integrated sources. Each uses one absolute
deny-list path resolved from the invoking process. Submission can stop at the
message before it reaches the source scan. Submission lands by compare-and-swap only when the
gate passes, no privacy category is unchecked, and both verified trees
match the merge tree. A mismatch names the worktree or index and its differing
paths. A refusal leaves branch refs,
the caller's files and main unchanged. Qualification records live under the
cache's `qualifications/`, keyed by revision. The qualification record and queue stdout copy the
gate's `budget_misses`, and the landing summary counts them. The queue runs the
gate once; a failed gate refuses the candidate without a retry.
Refusal reasons start with a kind such as `budget-exceeded`, `unit-failed`,
`check-failed`, `ownership`, `merge-conflict`, `message`, `table-schema` or
`interrupted`.
Their `cost`, also on queue stdout,
records build seconds, test seconds, commands run and unit rows reused.
Queue `phase_seconds` separates authorization, merge, integration and gate.
The submission verdict also includes the final ref update.
The qualification record is written once, before main moves, with `wall_ms`
measured up to that write. The landing line on stderr divides the queue run
into gate and integration, and push. Push measures the local ref update.
Gate and integration covers the rest of the run, including admission, merge,
worktree setup and cleanup, the gate, writing the record and handling the
lease. A busy lease refuses the submission immediately. The queue binary's
build and startup precede the clock. Printing follows it.

When units run, stderr also lists up to three units by combined step wall
time, including any confirmation. Prerequisite steps (`prerequisite_steps_ms`)
count the full wall time of steps that precede the check and use the build
allowance. A `prepare` of `cargo build && sleep 1` counts both commands. A
`prepare` of `cargo test --no-run` followed by a shell check uses the test
allowance. Estimated waiting (`estimated_waiting_ms`) sums each step's wall
time minus its reaped processor time, with a floor of zero per step. Parallel
work can hide waiting in this estimate. Both figures are shares of the unit's
wall time and can overlap.

For N selected units with passing qualification receipts and unchanged tools
and gate version, the queue executes only the units whose inputs have changed
since qualification. If K of the N units have new keys, at most K commands
run, with identical commands sharing an execution. Unchanged main and an
identical merged tree give K=0. The gate still checks the integrated revision.
For a changed input, the queue lists the repository-relative path and the
latest intervening main commit that changed it. A difference without a match
in main's history is reported as `cause not found: <path>`. The queue holds its lease
through merge, gate and the compare-and-swap of main.

`queue_work_after_main_moves_is_bounded_by_changed_inputs` qualifies N=8 and
N=64 distinct commands, then changes one input on main and checks the exact
unit set that ran. A seed that invalidates a second receipt fails the
one-unit expectation. A second seed invalidates a different receipt and
fails the two-unit expectation for the first seed. Cause lookup takes one tree diff and one main
history read per submission with input misses, plus at most one blob read per
changed control-file object. With D paths changed in the merged tree, at most
2DK path projections run for K misses. The path count excludes Git's internal
traversal and the existing work of discovering inputs and looking up receipts.

## Hourly

### Windows desktop checks

On a dedicated Windows 11 desktop, start the Linux dispatcher from the
Windows Subsystem for Linux in a checkout accessible to Windows Cargo.
The two Windows desktop units run `cargo.exe` with the native MSVC toolchain.
Set `EXACT_WINDOWS_DESKTOP=1` only for an unlocked test session with Japanese
input, English spelling and color emoji. The tests send system input and
use the clipboard. Set `EXACT_WINDOWS_GPU=1` for the hardware graphics checks.
Both units reserve `windows-desktop` and run tests serially. Missing capabilities
appear as unmet requirements. The editing cost checks run without a desktop.

### Seeded defects

The Linux `defects-census` inventories the grid in `defects/defects.toml` and the
owed tests in `defects/ignored-orphans.toml`. A row with an `awaited` reason is
an obligation: it has no `expect`, and names both a candidate unit and seed or
neither. A row without `awaited` is active and names a unit, a seed and a
single-line `expect`. A unit and seed name rows of one platform only, since one
run prints every seed the unit holds. The census and the runner refuse any other
shape before a row is selected.

For each active row the census requires the platform's hourly unit
`defects-<platform>`, with no `awaited` and with the `unavailable_exit` of the
row's candidate when it declares one; a literal witness print in the candidate
unit's declared sources (single-line or canonically wrapped after the log call
and optional stderr target, outside line and block comments); and one record in
`defects/witnesses.jsonl`, written by the runner, that qualified the row's unit,
seed and diagnostic with exit 0 at a named revision and tree. Its scan cannot
resolve calls, conditionals, or dynamic seed names.

`exact-loop defects --platform <platform>` runs the active rows on that platform.
Without a filter it runs all active rows. Use `--id <id>` to run a specific row,
including an awaited candidate. The runner refuses a working tree that differs
from `HEAD`, so a record names the tree that printed it. A candidate runs as its
hourly row would: requirements, its `build_prepare` or `tool_build` (a simple
Cargo build exports the tool map to the later steps through `EXACT_TEST_TOOLS`),
then `prepare`, the derived Cargo build and the check, under hourly's deadlines.
Its preparation and check see the row's platform in `EXACT_DEFECTS_PLATFORM`, so a
unit that serves several platforms may run that platform's leg alone. A unit shared
by several rows of one platform runs once, and once for each platform whose rows name
it. Only a check that exits zero and prints
`seed refused: <seed> :: <diagnostic>` qualifies; for an active row the
diagnostic must contain `expect`.

The runner writes one JSON line per selected row, even on a refusal. Each record
carries the status (`qualified`, `refused`, `unavailable`, `interrupted` or
`not-started`), the matched witness, exit status, Git revision and tree, defect
platform, and SHA-256 of the captured output. The exit, witness and digest come
from the check's own process; each is null when the check did not run or was
stopped. The default platform record is `target/defects/<platform>.jsonl`. Use
`--record <file>` to write to a fresh file in an existing directory.

A signal stops the running candidate with its process group, records the
remaining rows as not started and starts no further unit. When every candidate
that ran exited with its own `unavailable_exit`, the runner exits with that code,
which the hourly unit declares. Inside an hourly row, each process group an
`exact-loop` process starts holds a member that kills the group when that
process ends, so a kill of the row reaches nested candidates.

### Dispatch

`scripts/hourly --tier hourly|daily|all` picks the rows: `hourly` (the
default) runs the workspace commands and every row not marked `daily`,
`daily` runs the `daily` rows and the hourly publishers whose caches they
read, and `all` runs both. The record gives the
`tier`; a daily run writes `daily/<revision>.json` and an `all` run
`all-tiers/<revision>.json`, so neither replaces the hourly record. The replay
and its timing audit project the hourly tier of each host, macOS and Linux,
against the same ceilings in `loop/tables/replay-ceilings.toml`.

Use `scripts/hourly --only <unit>[,<unit>…]` to name hourly units on this
host. A unit outside the run's tier is refused with the `--tier` that runs it. The dispatcher keeps whole commands and their required publishers,
including each command's preparation. A blocking unit with an isolated Cargo
preparation can also run in a subset. The dispatcher refuses unknown and
other-host units before starting any command.

A subset run writes `hourly-subset/<revision>-<selection-digest>.json` in
the cache. Its `subset` object lists the sorted requested units before
including grouped units and dependencies, and the `--only` arguments as
given. Completed subset records have status `subset` and carry no full-tier
qualification. The summary gives the subset command count and the host's
total command count. A subset shares the checkout's build directories and
the machine's content-keyed caches with full runs. Its record and logs stay
apart, and it prunes nothing. A subset takes the same checkout lock as a full
run. Use a separate checkout for concurrent runs and arrange their machine
resources separately.

`scripts/hourly` builds the command list for both tiers, then keeps the
current platform's unit ids and the commands they select. It runs in place
with no wall budget. macOS also runs `cargo test --workspace
--no-fail-fast`, `cargo clippy --workspace --all-targets --keep-going` and
`cargo fmt --all -- --check`. The lint row reports warnings and fails on
deny-level lints and build errors. The formatting row records a ceiling of 79 distinct
files with drift; added lines are still checked by the gate, and old drift may
shrink. A formatting error or an increased file count fails. The gate's revision checks
refuse a hunk of the pinned toolchain's rustfmt, run with the crate's edition on each Rust file the
change touches, that overlaps a line the change adds; the hourly whole-tree check still reports the
drift on every other line. A budgeted command admitted alone takes three processor
readings when preparation and execution costs are comparable. On macOS,
the record's `processor_class` reflects the OS, architecture and physical
core counts. The Mac budgets were measured on Apple silicon with a majority
of performance cores (`hw.perflevel0.physicalcpu_max` greater than half of
`hw.physicalcpu_max`). On that class the smallest of three readings can
exceed `budget_ms` and fail the row. A Linux row can be judged against its own
`linux_budget_ms`, using the smallest declared budget when rows share a command.
Other readings carry `budget_judged = false`. A budgeted
command running in parallel retains one reading. Any failed check fails its
row even when a later reading passes. Commands without a budget run once.
The hourly runner uses the gate's process-group executor. `prepare` and
`check` run separately and both must exit 0 to pass. Each machine writes its
own JSON record to `hourly/<revision>.json` in its local cache and prints it to
stdout. Read both machines' records when both have commands due. Each record
includes the revision, tree, host and each command's unit ids, status, exit
code, seconds and diagnostic tail. A failed or timed-out command also has a
`log_file` path relative to its JSON record. The summary prints the path.
The first unit names the log at `hourly/<revision>/<unit>.log`. Grouped units
share that file. Copy-row names escape `%` and `/` in filenames. Workspace
commands without a unit use `@workspace-test.log`, `@workspace-clippy.log` or
`@workspace-fmt.log`. Each file holds up to 16 MiB. A larger log keeps the
first 4 MiB and as much of the last 12 MiB as fits alongside the line that
reports the dropped bytes. Publication removes the log directories for
records older than the newest eight. The JSON records remain. When Linux has
nothing due, it prints one line, writes no record and exits 0.

Each hourly invocation holds `exact-hourly.lock` in the checkout's Git
directory through pruning, dispatch and record publication. A second hourly
invocation on that checkout refuses while the lock is held. Before dispatch,
hourly lists `target/hourly/` once and keeps the private targets of this host's
selected commands and the shared `prebuilt-artifacts` directory. When none of
the selected commands has a private target, hourly reports that it skipped
pruning. A private target uses a SHA-256 digest of the command, preparation
commands and grouped unit ids. An early Cargo row, one that builds beside
shared compilation, instead holds one of four pooled `early-target` slots at
admission and builds in that slot's directory (a digest of the slot), so a run
keeps at most four early targets however many early rows it has; the replay
holds early rows to the same pool. The loop reserves the name `early-target`:
a row's `exclusive` or `settings.hourly_resources` naming it is refused. Every
tier's targets stay live in pruning, and rows of different tiers never share a
command, so a tier's run builds in the targets the other tiers' prunes keep.

Pruning removes stale directories with 64-character lowercase hexadecimal
names. It unlinks recognized symbolic links without opening their targets,
including links inside a stale directory. The walker stops at volume
boundaries. On Linux `openat2` with `RESOLVE_NO_XDEV` also stops at same-volume
bind mounts. Use real directories on the same volume for `target/` and
`target/hourly/`. Pruning guards against an incorrect root, an empty selection,
foreign names, symbolic links, volume boundaries, configured destinations and
concurrent hourly runs. The checkout lock is the only coordination, so a process
running as the same user can still move, replace or mount entries in
`target/hourly/` during pruning. Before deleting anything, hourly compares
the device and inode of each deletion candidate with the ancestor chains of
the configured Cargo, cache and shared preparation destinations; the cache
destinations include every tier's record and subset record directories. Each stale
directory is opened by name relative to the hourly directory, emptied through
its descriptor, then removed. After an interruption the next prune can finish
the directory under its original name.

The one-line stderr summary gives the directory outcomes and the approximate
change in available space.

- Removed directories contribute to the removal count.
- Entries left alone include foreign names and top-level volume boundaries.
  Recognized top-level symbolic links are unlinked outside the directory counts.
- A partly removed directory gives the path where pruning stopped at a volume
  boundary. Pruning continues with the other entries.

Use `--no-prune` to skip pruning or `--prune-only` to prune and exit without
dispatching or writing a record. A partly removed directory makes
`--prune-only` exit nonzero after the summary. An ordinary run proceeds
to dispatch.

The live set takes one insertion per selected private target. If the root has
E entries and the walk visits R descendants, pruning visits E + R entries
and opens one listing for the root and one per walked directory. Live
directories contribute only their entries in the root. Candidate
identification reads metadata at most once per root entry. Each configured
destination uses one metadata probe per ancestor prefix examined, with one
link read per symbolic link followed. Pruning measures free space twice.

After pruning and before dispatch, hourly requires 32 GiB available to the
invoking user on the filesystem holding `target/hourly/`. Before that directory
exists, it measures `target/` if present, otherwise the checkout root. Live row
directories and configured Cargo directories on other volumes fall outside this
measurement. A refusal gives the available and required bytes. This initial floor is a headroom estimate for
an existing cache. Adjust `MIN_FREE_BYTES` in `loop/src/hourly/storage.rs`
when a full run's peak writes have been measured. The check also applies to
`--no-prune`. On a full volume, run an already-built runner from the
worktree root with `target/debug/exact-loop hourly --prune-only`, because
`scripts/hourly` builds the runner first.

The log holds at most 8,000 characters, with generated reasons at the head.
Recognised diagnostics are `error:` or `error[` at the start of a line or after
`: `, `"level":"error"`, `panicked at`, a test line ending in `... FAILED`, and
lines starting with `(fail)` or `fatal:`.
If the first diagnostic would fall outside the tail, the record keeps up to
three lines starting there, at most 512 characters per line, followed by an
omission marker and a disjoint tail, and otherwise keeps just the tail.
A row that fails as declared has status `awaited`: the record lists it with its reason
and event in `awaited`, counts it in `awaited_count`, and counts it neither passed
nor failed, so a record whose only red rows are awaited passes. An awaited row that
passes fails, naming the event, until its `awaited` is removed.
An interruption stops scheduling immediately, marks the active command and
record `interrupted` and lists every unstarted command in `not_started`. Each
unstarted command carries that status. The record is written before returning.
A run that reaches the end has status `complete`, including runs with skips.
Skips and interruptions set `passed = false`.

`passed_count`, `failed_count` and `skipped_count` count commands, with shared
command records counted once when their requirements and unavailable exit codes match;
a quiet blocking row takes three readings. An absent requirement is
named in the log tail; that command does not run, pass or earn a receipt. Skips
also appear in `gate --all`, alongside the hourly commands that could run here.
Strict web conformance requires reference `app.plan` targets under its default
wasm root; the copy row retains that debt. The Ibex suite probes the default
Keychain on macOS with prompts disabled: it must be unlocked and support a
fresh temporary write, read and deletion. Other platforms need no Keychain.

## Limits

The pieces check counts Rust lines containing code, excluding blank lines and
line or block comments, with trailing comments still counting as code. Its line
scanner does not open a block comment after a double quote on the same line,
so quoted glob patterns cannot hide subsequent code. It still treats `//` inside
strings as a comment: a comment-shaped line inside a multiline string is
undercounted. Fixtures pin both cases. Other source
languages retain their line count. Ceilings retain their proportional headroom when remeasured from physical
source lines; the corrected quote handling restores previously uncounted code.

- Optional-feature dependencies: selection reads Cargo's default-feature graph.
  Covering these requires resolving the feature set declared by each command
  and testing selection with an optional dependency fixture.
- Brace and concatenated include forms: input discovery reads literal includes
  with parentheses. Covering the other forms requires parsing their delimiters
  and constant string expressions, with negative input fixtures.
- Build-script input comparison: an outside input declaration is required, but
  is not compared with what the script reads. Closing this requires recording
  the script's reads and comparing them with its declared inputs.
- The wrapper builds the gate before the gate's clock starts; its build remains
  outside the reported unit cost.

A package with a build script whose inputs are not declared is selected by every path (`cli`,
`diag`, `scene` and `plan` today), so every change runs their units.

### Hourly artifact execution

The hourly dispatcher derives compilation and execution from each declared command.
It compiles recognized Cargo test, build, run and clippy commands alone with JSON
artifact output. For these builds, a command that sets `RUSTFLAGS` drops any
inherited `CARGO_ENCODED_RUSTFLAGS` so Cargo compiles the declared configuration.
Preparations stay attached to their checks: a row that prepares
inputs runs its preparation and check together under declared build ownership. Identical compilation arguments share one build within the
invocation; each declared filter still executes. Test filters and harness arguments are retained. Tests run
from the package manifest directory with its Cargo package variables, Rustup toolchain selection, binary paths and
library search paths. Test harnesses are copied before a subsequent build can replace
them. Paths to package binaries still name Cargo's output. Implicit and explicit
doctests compile and run during preparation because stable
Cargo does not emit reusable doctest executables. Compilation failures do not stop
unrelated rows. The record separates `build_seconds` from each row's run seconds.

A parsed `cargo test` with a literal relative `--manifest-path` to a tracked
manifest in another workspace selects that workspace's private target. Explicit
doctests, Cargo feature flags and preparation in a different workspace keep shell
execution. The build key includes the workspace root. If Cargo cannot classify a
tracked candidate manifest, discovery reports Cargo's error. Standalone declarations
have no tracked manifests.

An undeclared, plain Cargo build preparation for another tracked workspace and its
check receive the same private `CARGO_TARGET_DIR`. An opaque check still reserves
`build-directory`. Declared shell pairs use their configured output directories.

Other shell commands that build or commands that select an explicit target directory
declare `builds = "<reason>"` and name their output directories and platform services
in `exclusive`. A copied row's declarations live in `settings.hourly_builds` and
`settings.hourly_resources`, keyed by its exact check command. The blocking table
check refuses hourly shell rows without a build declaration. An omission discovered
at execution still runs under exclusive shared-directory ownership: Cargo gets a private
build directory when its arguments allow it, `execution` becomes `undeclared`, and the
row keeps its actual exit status. Both explicit `--target-dir` forms retain shared ownership. Hourly-only settings leave
ordinary blocking selection and receipts unchanged; the whole-table policy still
reads them, and blocking budget settings retain their global effect. The development count
`undeclared_builds` records these calls; `denied_builds` remains zero.

Named resources exclude only overlapping users. Artifact snapshots, package binaries and
dynamic-library paths remain under the shared build directory, so their readers exclude
its writers through execution. The shared compiler prepares executable artifacts for
product publishers and readers in `target/hourly/prebuilt-artifacts`, which no check
rebuilds. Private output directories remain independently owned.
Cargo rows using a private output directory can start beside shared compilation.
The runner sets their target directory and refuses an inherited target override.
Opaque build commands and scripts keep shared-directory ownership where the
dispatcher cannot establish private outputs. The device checkout-path comparison reads
the prepared device catalogue for the first capture and compiles the second
checkout in its own directory. Each linking check
owns the directory for its plan, sites and stripped executables.
An explicit `quiet` survives later settings. Shared compilation reserves the union of its
preparations' exclusive resources, so an early row cannot overlap a conflicting preparation. `simulator` has the table's
`settings.simulator_limit` capacity (default two) and `browser` has
`settings.browser_limit` (default four); either refuses zero. A row owns one
browser slot, and one simulator slot unless it declares a higher
`simulator_slots`; a simulator row's default test thread count is one. Product
and catalogue output resources still exclude conflicting Apple writers, independently
of the device capacity. `quiet` reserves the whole machine for a judged budget.
A build declaration does not imply quiet admission. Each command records its requested
`resources` and shared binary-path `shared_resources`; the record also retains the
configured simulator and browser limits. A record written before the browser
pool, which has no `browser_limit`, reads as a limit of one.

An hourly Cargo row declares one cache with `publishes` and holds it exclusively.
Rows name that cache in `prebuilt` to run as shared readers after its publisher
passes; a reader is in its publisher's tier, or the table is refused. A ready publisher has priority over other checks that could keep its
cache occupied. The record marks blocked readers `refused`, names their
publisher and counts their verdicts separately from failures and unstarted rows.

The Apple archive publishers snapshot the simulator or device catalogues under
`target/skelios/published`. The input key covers the resolved local sources,
including patched dependencies, the recipe, compiler flags, toolchain and SDK.
The publisher writes the stamp after copying the archives and moves the complete
directory into place atomically. Readers supplied with `EXACT_HOURLY_PREBUILT`
recompute that key before staging or linking. Missing or stale publications
name the catalogue to rebuild.

Each row has a private product staging directory and Swift module cache. A row
that stages a product under a fixed shared path declares that exact directory as
an exclusive resource. The recorded Apple writes check refuses overlapping
writers admitted by the scheduler. From the repository root on macOS, run
`scripts/hourly refresh-apple-trace ROW...` with the affected unit ids.
The hourly dispatcher runs those rows and their catalogue prerequisites
serially. Keep other commands out of this checkout's build directory during
the refresh. Before and after each row, the recorder lists files under
`target/` and compares modification times and sizes. A same-size rewrite
appears in the trace when its modification time changes. A rewrite that
preserves both values is invisible to the recorder. It records staged
products under the row's id and skips private compiler scratch in the
hourly guard directory. Files created and removed between listings are
outside the comparison. The hourly `xcrun` guard records `simctl` verbs and
refuses `create` or `boot` without a simulator reservation. Slot counts use
the greater of the reservation and the peak inferred from attempted
`boot`, `shutdown` and `delete` commands. A warm pool retains its
reservation. The table test counts zero slots without a reservation.
The recorder rewrites the requested entries together once every requested row passes
and finishes its capture. A warm build that finishes in shared preparation
produces no capture and fails the refresh.

Limits of the trace. The capacity comparison covers entries with a slot count.
A doctest runs while Cargo prepares the row, before the capture
begins, and its writes are not recorded. The guard reads the verb alone: a
device booted by `simctl bootstatus -b`, or a call that puts `--set` before
its verb, is not counted as a boot. A unit moved into the blocking tier
leaves this audit. The entry's digest covers the entry's own fields; it shows
which identity a recording was made for, and it does not prove a recording
was made.
If a row cannot be recorded yet, leave its recording intact and set
`"provisional": true`. Both hourly table tests fail on each provisional
entry and print its refresh command. A successful refresh clears the marker.

The gate checks the trace when a unit declaration or the trace changes.
It compares each retained macOS hourly row's timing identity by id and
checks the digest binding that identity to its footprint. The identity
includes the check, its `prepare`, and any separate `build_prepare` or
`tool_build` step. Provisional entries allow a landing while the recording
is pending. A trace edit also checks the base trace for dropped entries
whose rows still run. If an id disappears and its timing identity survives
under another id, move the trace entry with it. Any live row without
an existing trace may run without an entry. The hourly summary counts
macOS hourly simulator rows with no trace entry. The audit reads one
current trace and at most one base trace, without running a unit. A
row's digest reads its recorded footprint once. Rename detection
indexes each macOS hourly declaration once and looks up one identity
per orphaned entry in the traces read.

An hourly row may declare `build_prepare` for compilation that produces no source
inputs for its check. Preparation and the check hold the row's resources through one
admission. Artifact derivation runs only for supported Cargo commands; shell checks run
as declared after preparation. A row declaring both `prepare` and `build_prepare` is
refused at table load; put their ordered steps in one preparation command.
The record names the command in `build_preparation`, its starting offset in
`build_start_offset_seconds`, and its cost in `build_seconds`; run time starts afterward.
`hourly_seconds` overrides the recorded scheduling estimate without setting a processor
budget. Existing `prepare` stays attached to its check when it selects generated inputs.

The hourly tier still checks declared budget shape and selection sums. Doctests run
during preparation. Those artifact rows retain their total CPU reading and leave
`budget_judged` false because the budget includes preparation.

`EXACT_HOURLY_WORKERS` sets the dispatcher worker count; `EXACT_HOURLY_TEST_THREADS`
sets each test executable's default libtest thread count (including declared builders). Both accept positive integers
and default to available processors; the test thread default also honors `RUST_TEST_THREADS`. Explicit declared `--test-threads` arguments win.
The record includes the resolved values as `workers` and `test_threads`.
No hourly receipt is reused.

A deadline ends a hang; it is not a budget. Each admitted check gets four
times its measured wall time or its larger `hourly_seconds` estimate, and at
least an hour: the measurement is of the check alone, and beside the tier's
other workers a check has taken twelve times that. The recorded wall time
covers the entire check, including repeated samples. An apportioned replay
reading can be based on processor time, so it supplies no deadline.
Preparation gets four times its own measured wall time and at least an hour.
Cache publishers and preparation owning the Apple catalogue get at least 90
minutes for a cold build.

An expired phase stops its process group and records `timed-out`, its phase,
allowance and elapsed seconds, and the last output. A timed-out publisher's
readers are refused. Independent rows continue, and the timed-out row counts
toward the run's failures.

At dispatch start, the tier prints the sum of the scheduled phase allowances
and helper waits beside the cold replay estimate. This serial sum bounds
subprocess waits even when all phases run separately. The replay estimates
elapsed time with 18 workers. Discovery and pruning precede dispatch.

The process wait probes readiness and the deadline once per 5 ms sleep, with
one initial readiness probe and a deadline check before launch. Across P
processes and T seconds of active wait, this is at most P + 200T readiness
probes and 2P + 200T deadline checks. Each phase computes its deadline once.
Hourly deadline handling adds zero wait probes and stops sampling at expiry.

For N distinct commands, A selected executable/filter pairs, W workers and at most R resources
per command, the dispatcher admits each command once, launches at most 3A executables,
and inspects at most 4N²(W+1)(R+1)² scheduling candidates, including prerequisites.
Source verification takes at most four inventories per command. The build-request count has two slots per distinct command, one for preparation
and one for obtaining the test artifacts. The dispatcher can reuse an identical
compilation request. Retained artifact bytes add zero run-phase Cargo calls. Artifact-phase undeclared calls use private directories
and refuse output overrides; opaque fallback rows retain exclusive shared ownership.
Overlapping shared writers are zero. Development records carry these counts.
The blocking artifact tests run one dispatch case. The hourly artifact test
runs 8 and 64 generated cases with and without a declared tool, and with
readers of one published cache. Each filter accepts a test. Seeds exercise
excess admission scans, undeclared builds, overlapping writers and a reader
overlapping a writer.

The replay models each host's hourly selection, macOS and Linux, with its
current command grouping, prerequisite order, resource ownership, quiet
admission and simulator capacity, and holds each to the same ceilings. A
command whose rows are split across the hosts shares one timing identity and
is refused. Put one JSON object per line in
`recorded.jsonl`. An identity consists of the command and its `build_prepare`
text. These paths trigger the timing audit and ceiling replay:

- `loop/tables/units.toml`, the unit files in `loop/tables/units/`, and top-level
  `copied/*.toml` declare the jobs and resource limits.
- `Cargo.toml` and `Cargo.lock` at any depth can change workspace membership
  and its generated package jobs, even when those jobs have retained readings.
- `loop/src/hourly.rs`, `loop/src/gate.rs`, and `loop/src/units.rs` group and
  construct the jobs. `loop/src/hourly/{artifacts,replay,schedule,timings}.rs`
  determine artifact ownership, admission and the timing projection.
- `recorded.jsonl` supplies the readings and `replay-ceilings.toml` supplies the bounds.
  Each must be a regular file at exactly one of `loop/src/hourly/` and `loop/tables/`.
  The queue compares the files across revisions using the path each revision contains.

Location checks also run on unrelated edits. Those edits skip the timing audit and replay.
Each missing row carries an apportioned JSON
line in the gate failure's `append.line` and its destination in `append.file`.
Read the line as raw text, for example with `jq -r '.failures[].append.line // empty'`.
Its seconds use `hourly_seconds` when declared, the blocking measurement
when available, and zero otherwise. Separate jobs that share an identity are refused.
The timing file keeps every base line in order. Append a line to add an identity or to
read one again: of an identity's readings of one evidence kind, the last line wins. A
measurement outranks an apportioned reading in either line order, unless it read no run
seconds, which is a run that did not execute its check. A change that appends two
readings of one kind for one identity is refused and both lines are named, so a merge of
two changes that each read it is refused. Timings default to measured. The historical dispatcher
comparison looks up the same identity in the fixed `dispatcher-baseline.jsonl` record.
Each phase accepts finite durations from zero through 86,400 seconds (one day).
The audit names the first invalid line. It caps the sum of recorded phases at
2⁵² seconds (2³¹ on 32-bit hosts) to keep rounded replay growth representable.

The gate uses the greater of the warm and cold readings for each time ceiling.
The full time ceiling covers all readings, and the measured time ceiling covers
measured readings alone. The gate also counts real jobs with exclusive ownership
of the shared build directory, excluding synthetic compilation. A refusal prints
the higher time or the writer count and the integer entry to append to that
ceiling's `grow` array. Each ceiling sums its base and every `[amount, "reason"]`
entry. Git's union merge keeps independent additions,
and the queue checks that changed union files contain both parents’ additions. For
ceiling files, a deletion or replacement can land only when the other parent leaves
that file alone. The hourly replay prints a fold notice for each full-schedule
reading more than 60 s below the full time ceiling.

For N jobs including shared compilation and E prerequisite edges, each
simulation allows 2N(N + E) probes across eligibility, prerequisites and
resource admission. A simulation stops at its first excess probe or when no
remaining job can start. The audit parses each current timing line once and
runs up to four simulations. A changed timing record also gets one forward
comparison of its base and current lines. Development gate verdicts report
timing lines and admission probes in `work_counts`.

The replay prints the warm and cold completion times, measured-only projections,
simulator share and critical paths. `APPORTIONED_ROWS` lists the active
command and preparation pairs still using estimates. The measured-only
projection excludes those estimates. The replay refuses omitted rows, a third
simulator holder, an early reader, overlapping readers and writers, and
serialization that prevents independent builders from starting beside shared
compilation.

The table pricing and tier fixtures block. The hourly table-check partition
also tests the replay's resource admission.

### Lock freshness

`target/debug/exact-loop locks` checks every tracked or unignored `Cargo.lock`
beside a manifest with `cargo tree --locked --offline --depth 0`. Cargo
resolves without downloading sources or writing locks. The JSON lists every
failed lock, its diagnostic, and the offline refresh command. Extra unused
packages that Cargo accepts are outside this check's scope.

The blocking row declares `cargo_inputs = true`: discovery adds every tracked
or unignored `Cargo.toml` and `Cargo.lock` as an input, including the complete
root files. Source edits elsewhere reuse the receipt. The layout trial's
existing preparation supplies its generated patch manifest before the check.
For N locks the check runs one inventory and exactly N Cargo commands,
independent of retained source and build-product sizes; JSON prints both counts.
The acceptance tests check 1 and 8 locks and refuse an implementation that
runs Cargo twice per lock. Cargo's internal resolution work also depends on
the manifest closures; the command count does not bound that internal work.

The blocking tool-path audit reads tracked and unignored source paths across
the repository, including extensionless scripts with a shebang. A fixed lookup
in another package selects the audit and changes its receipt. An exception names
its occurrences and the reason they can remain. The first table has a ceiling
of 44 occurrences, and comparisons with `main` enforce shrinkage from the
entries it holds. An exception can require a shared owner. Native cache resources
permit specific Apple catalogue target arguments, with the row's private
`CARGO_TARGET_DIR` still enforced.

A simple Cargo `build_prepare` or `tool_build` exports JSON executable artifacts
through `EXACT_TEST_TOOLS`. For the test tool locators, a supplied map is
the only source of tool paths and a missing entry names the tool and its build
command. The session, draft compiler and web compiler consult their standalone
overrides only when the map is absent. A standalone test can obtain the Cargo
artifact through `tools/browser/cargo.rs` or `tools/browser/paths.mjs`.
Same-package tests can use Cargo's executable variables directly.

Budget reports enumerate blocking readers. The policy compares the projection
with complete dispatcher selections on the real table and with eightfold
fixture sizes. Seeds omit a path and move a path to a different row. Per-path
work examines at most the unit count.
