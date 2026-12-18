# Web emitter internals

The [web emitter reference](README.md) describes what a build publishes.
This guide covers the emitter and its checks. The byte measurements below
describe individual comparisons. See [the ratchets](ratchets/) for the
current ceilings.

## Results and provenance

The routed development publication exposes `sessionHost` on its mount. Its
style table is printed by the same lowering as the release publication. A
checked token edit rebuilds that table against the host's launched design
and accepted edits, then replaces the page's table and patches its existing
nodes. The notes token `note.ink` answers `Kept`: URL, field contents, focus
and request capabilities survive. Relaunch restores the launched design;
the session's journal reapplies edits. The host never writes `app.forma`.

`Style` finds the rendered element by test id and reads `getComputedStyle`;
colours are normalised to `#rrggbbaa`. Its property names come from the
emitter's style table. The browser test compares every computed property on
every rendered node with a fresh publication built from the edited design,
and refuses colour drift, a reload reported as kept, and a read from the
emitted table instead of the presented node. This surface ships only in
development. Release publications retain their bytes.

`build(&Build)` returns `exact_op::Envelope`. The verdict and exit status
come from `exact-diag` findings. The builder measures Brotli at quality 11
and window 22. Tests measure the same files with the `brotli` dev dependency.

The input hash includes length-delimited source names and contents.
The compiler's node map supplies each declaration's source range for the
[development build](README.md#results-and-provenance). For example,
`why(site, "/#0")` returns the range of hello's text declaration.

## Diagnostic records

These records use `exact-diag`. Their ids are declared once in this crate
pending admission by the diagnostic catalogue's owner. The Exact executable
provides the builder through its `--static-web` mode.

## Verification

```sh
bun install --frozen-lockfile
cargo test -p exact-static-web
bun test web/tests/browser.test.mjs
cargo clippy -p exact-static-web --all-targets --no-deps -- -D warnings
cargo fmt -p exact-static-web -- --check
```

The browser test first tries `tools/browser/launch.mjs`. When its helper
imports are unavailable it launches an owned headless Chrome and speaks
DevTools directly. The server is std-only Rust inside the integration-test
process, on an ephemeral port, with independent connections for preconnects.
The font measurement is a separate browser-native probe. Its metrics feed
the copied kernel's text-measurer seam; the kernel lays out the same plan
at 390 × 844 and 1200 × 800. No output-page box feeds the oracle.

`ratchets/` holds delivered byte ceilings, including inline CSS.
`ratchets/hello.toml` holds the static hello ceiling. A count above its recorded value fails and names the new number;
shrinkage passes. Script tags, event attributes and module preloads fail, and the
browser independently checks that no script runs. The dependency closure
and the reason for each direct dependency are in `DEPENDENCIES.md`.
`tests/two-copies.html` is the embedding fixture.

## Active regions

`apps/web-fixture/counter` is the counter-only entry. Its `/` is static and
`/counter` activates in place. The complete fixture publishes its other routes,
including the marketing page and its hero image. Its closure has separate
ceilings in `ratchets/fixture_root_routes.toml`.

`src/lowering.rs` rewrites the reached plan bytecode to the literal, variable
and call representation of LLP 1177.009. A single JavaScript printer reads that
representation. The plan supplies the initializer, assignment and text
expression; no counter transition is authored in the emitter. Numeric addition
and number-to-text conversion are target primitive boundaries checked by the
shared engine trace. Resource settlement and URL spelling run through the existing runner and router; no new resource or router rule source is introduced.

The counter's document and script have separate raw and Brotli ceilings
in `ratchets/counter.toml`. Each press stops propagation at its innermost
handler, matching the engine. Hello
is held at 286 raw and 118 Brotli bytes, and two static copies at 466 raw and
170 Brotli bytes, both with zero script (`ratchets/hello.toml` and
`ratchets/two_copies.toml`). Brotli uses quality 11, window 22.

The same `counter/slice.toml` runs through `exact_engine_slice` over
`exact_core_engine` and through Chrome. A variant changes the initial count
to four and the increment to three, with an unreachable action, and runs both
ways too. Browser checks retain the existing nodes, exercise pointer input,
count two mounts independently, and read the initial HTML with JavaScript
disabled. Seeded emitted pages add two, target the heading instead of the count,
or share state across mounts; the unchanged acceptance path refuses each. Nested
pressables are compared with the runner after the same inner press. Seeds that
let that click bubble or print the unreachable action fail those same checks.

Step 2a selects the fresh emitter. `trials/web-copy-cut/README.md` records the
cut copy, shared cases, closure components, semantic line counts and twenty cold
Chrome loads per document. `bun trials/web-copy-cut/run.mjs` reproduces the
comparison; its own unit runs hourly.

## URL snapshots

Fragment support needs router-encoded fragment preservation, projected target
identities, and a navigation/anchor agreement test including Back.

The shared `products/slice.toml` runs through `CoreEngine` and Chrome:
open all four URLs, inspect the list, follow Storage, Back, and follow Light.
The browser seeds replace a filtered list with all products, give Storage the
wrong href, and insert a script element; the same acceptance refuses each.
A separate build seed links to an unbuilt state and checks the refusal's range.
The existing keyed-static-loop and repeated-active-site checks remain in force.

All products documents ship zero script closure bytes. The total document
ceilings are 1091/294, 962/278, 839/257 and 710/231 raw/Brotli bytes for all,
Storage, Light and absent respectively. The navigation root contributes 18 raw
bytes of position CSS so the native workload can replay the same entry. Brotli
uses quality 11, window 22. The bar retains its existing total-closure meaning:
294 bytes is the maximum HTML/CSS closure; `script_closure_ceiling_brotli_bytes`
is zero. No JavaScript, serialized answers, runtime or activation marker ships.

The products fixture reads the category with `searchParam` and appends the
query string to `path("products")`. The typed query test in
`tests/declarative_routing_1209.rs` checks the encoding of a named argument
to `path`.

## Admission census

`cargo test -p exact-static-web --lib census_tests -- --nocapture` compiles every
Contract file in `contract/corpus`, `apps` and the web fixture entries. Each file
is tested as an entry with its sibling sources and existing manifest, or a minimal
manifest where none exists. Rejected compiler inputs remain counted by diagnostic
id. The test reports every unaccounted item across all inputs in one run.

The plan supplies the expected handlers, bindings and resources. Projection records
each property and style it reads, and its markup disposition at the emission site.
The active emitter records handlers and text updates as script, navigation handlers
as native document links, and snapshots as build settlement. Static bindings of
inactive branches settle only when their transitive inputs are independent of all
handler-written slots. Document identity and native button/link roles are carried
by the HTML document and element semantics. Missing or conflicting dispositions
refuse publication with `web.static-required` and every missing item named.

The census uses the same preparation path as publication. Its retained emitter
mutations drop a handler, an href, a resource or a resource-dependent binding
before recording it. Each fails the unchanged census; neither mutation enters a normal build.

## Committed input and action parameters

`apps/web-fixture/draft` exercises assignment from a string parameter,
assignment of a constant and arithmetic on state, with ordinary and composed
input. A counted edit increments state before assigning the parameter, so the
comparison observes every invocation, including repeated text. Two buttons pass
different numbers to one action. The lowerer substitutes the plan's action
arguments for LoadParam and prints scalar assignments in plan order. Only reached
handlers, state and dependent text/value bindings enter the script.

The sixteen committed checkpoints in `draft/slice.toml` run through
`exact-engine-slice` over `CoreEngine` and Chrome. Chrome uses
`Input.imeSetComposition` for marked values and `Input.insertText` for the commit;
it also dispatches compositionend followed by a final non-composing input.
Every checkpoint checks the bound fields and text against the engine slice.
Marked values are browser observations, not engine events. Retained mutations
commit on compositionupdate, invoke twice, skip reconciliation on unchanged
assignment, pass a wrong parameter or omit a derive update. The same browser
acceptance refuses each. The no-op check observes both text mutations and the
input value setter. Size seeds exceed either raw ceiling by one byte.

Draft shares composition glue across its four inputs. A single input uses
inline glue. Both release variants accept native typing, Backspace and
clipboard paste. The browser checks the field and the accepted text after
each edit. Draft’s document and script ceilings are in `ratchets/draft.toml`.

## Asynchronous list resources

`src/resource.rs` prints the reached view, handler bodies, gates, shape decoder
and declared requests from the plan. It assigns dense names to reachable state
so an unused declaration leaves the output unchanged. The feed comparison
covers scalar state without persistence. It excludes source headers, request
bodies, JSON pointers, routes and mutations. `src/resource.js` bounds the
diagnostic lists.

The replacement definition under LLP 1172.011 step 3a must cover issuance and
capability authority, one-shot consumption, refresh supersession, gate transitions,
retained values, pending/failure projection, shape validation, cancellation and
transport completion ordering. The Lean, Rust and JavaScript targets must agree
on bounded asynchronous schedules; the small plan must cost no more than this
hand-written equivalent before generated rules replace it.

## Resource comparison

`cargo test -p exact-static-web --test feed` runs the shared slice through
`exact-engine-slice`, checks first paint and byte ceilings, and runs the engine's
blocking domain: 12 generated schedules and 23 checkpoints in under a second.
The normal browser suite includes that same domain and retained mutations.

```sh
EXACT_WEB_FEED_HOURLY=1 bun test web/tests/browser.test.mjs --test-name-pattern 'feed hourly'
```

The hourly domain is every word of up to four events after boot: refresh,
toggle, drop, and each issued ticket's success, status failure, invalid JSON or
one of the five FailureKinds. Old tickets remain selectable, so duplicates and
late arrivals are generated. There are 38,794 schedules and 191,577 checkpoints,
including each boot. This is a declared finite domain, not arbitrary programs,
bodies or unbounded schedules. At most two requests are live in this fixture.

A controlled HTTP server holds every request until release. Chrome performs
real fetches. The test replaces only the declared source origin with its local
server origin and normalizes it for comparison. Server request records compare
method, URL and body in order; server-side connection closure observes aborts.
Network failure is injected by DevTools at the held response; Timeout and Refused
reject the real fetch promise with named platform errors after its response.
Other outcomes use server status and body. The same ordered replies go through
`Engine::deliver` on `CoreEngine`. After every event the comparison checks texts,
released work, cancellations and every delivery verdict, including aborts.
Retained keyed rows keep DOM identity when replies change order. Equal keys
carry a per-key ordinal, so every duplicate is removed by an empty reply.
Gate status settles to a fixed point before requests receive capabilities;
releases follow declaration order. Refresh checks its gate before issuing work.
An initially open request uses the default cache mode. Explicit refresh and
reopening a closed gate use `cache: "reload"`. The comparison checks each
fetch against the engine's forced flag.

Mutations accept cancelled work, accept duplicates, let an old refresh overwrite
a newer reply, skip transport abort, lose Timeout's kind, retain failure after
a gate closes, or replace retained keyed nodes. Each is refused by the same
comparison using a schedule selected from the generated domain. Raw closure and
script seeds exceed their ceilings by one byte; census seeds omit a live
resource and a resource-dependent binding.

## Active keyed rows

The engine and Chrome run five checkpoints on a resource list with selection,
reordering, changed row text and removal followed by a press in the same task.
The engine's shown-input door refuses the removed row. Browser seeds replace
retained nodes, bypass the removed-row check or pass the wrong argument; the
same comparison refuses each. Both listener candidates pass those checkpoints.
The listener comparison measures both complete scripts, including the
selection display, and retains per-row listeners when they cost fewer bytes.
The repeated-handler path keeps its existing emitted bytes.

## Generated resource cases

The widened resource product crosses four key patterns (distinct, adjacent
repeat, separated repeat, all equal), five gate forms (slot, not-pending,
failed, and slot combined with each status), both gated resources, three
nesting forms and three authored style forms. Nine closed event words cover
success/failure in both slot states followed by refresh/removal, refresh of
both targets in both slot states, and a cacheable success followed by refresh.
The product has 3,240 schedules and 11,520 checkpoints. Together with the
four-event domain, hourly declares 42,034 schedules and 203,097 checkpoints,
without time sampling. Blocking selects words 0, 1, 2, 3, 6, 7 and 8 with at
most one non-default fixture dimension, plus every gate in both declaration
orders with default keys, nesting and style; the default gates extra on its slot and uses distinct keys, sibling
regions and numeric width. Every request records the engine's forced flag;
Chrome checks fetch cache modes and computed styles before and after activation.
The cacheable response carries a server request counter in its body. Chrome
reads it independently of the application decoder. Relative style fixtures
put a 1rem child under a 24px parent, so invalid CSS cannot hide as inheritance.
Constant live styles use the same typed CSS conversion as server projection;
other live style expressions are refused before publication. Multiple handlers
on one node use the same refusal in static and live projection. The handler
census separately counts emitted nodes against recorded and planned handlers.
The generated cases put a failure match inside a keyed loop and the loop
inside a match arm.

The forced flag is compared literally.
The retained waking-default and first-reload mutations fail the same browser
comparison, which checks both released records and actual fetch cache modes.

The live feed document costs 7,695 raw / 2,192 Brotli bytes and its script
6,554 / 1,953. Reusing the prior gate state adds no field and removes each
resource's initial enabled flag: the feed saves 6 raw bytes, its document
gains 4 Brotli bytes and its script saves 3. Hello, counter, products and
draft retain byte-identical outputs across all fourteen files.

## Mutation comparison

The saves product has 39,250 schedules. It retains the engine's mode, send,
assignment, reply-order and landing axes and the input, refresh and lifetime
cross. A continuation-presence axis admits real parallel source with no `then`;
parallel with `then` is outside the public language. The reverse-order coordinate applies to independent mutations and parallel
sends; one serialized queue has no second request to reverse. Deferred queue histories
retain waiting sends instead of forcing a landing. Executed histories witness
that distinction and automatic scheduling, rather than counting scenario names.

Twenty-three named fixtures, each with manual and automatic scheduling, cover:
parallel ordering and atomic in-flight overflow; reply-settlement rollback and
spent authority; a refused assignment preserving a ticket; a stalled queue head
beside another queue; slot and mutation-status refresh gates; state read by a
continuation; atomic two-send overflow and readmission; failed refresh recovery;
per-send URL and JSON arguments; 201, empty 204, shape and JSON failures, timeout
and refusal; clock-ordered continuations; waiting and armed work at pagehide;
and repeated list keys. Failure code, message and reason are rendered. The
carrier hook observes committed mutation state at fetch initiation. Comparisons
also read request redirect and credentials, retained row identity, and the
page's own verdict for input, waiting and disposal.

Blocking hostless selection is closed: every manual named fixture, automatic
state-reading, queue-overflow and refresh-recovery fixtures, plus the default
history in each legal mode/continuation pair, plus grouped parallel overflow
followed by disposal through an independent send. It runs the emitted page against
the runner trace. The complete hostless and browser products are hourly units.
Reference-only runs are not acceptance. Hourly hostless batches hold at most 64
emitted pages and aggregate every failure. Five primary artifact seeds change duplicate
consumption, failed-reply continuation, refresh release order, argument capture
and queue admission; each comparison requires the original page to pass first.

The engine forces a refresh after a failed or rolled-back mutation write when
no other pending write shows in the refreshed resource. Slot writes are
buffered until the action finishes, so both sends in one action capture the
original input even with a slot assignment between them. Across actions, each
send captures that action's current values.

The saves release document is 20,669 raw / 5,004 Brotli bytes; its script is
17,650 / 4,571. Brotli uses quality 11, window 22. A minimal resource page grows
from 4,750 / 1,668 script bytes to 11,868 / 3,763 when it gains one queue mutation
and a send handler: +7,118 raw / 2,095 Brotli. Its document grows by 7,118 /
2,091. The mutation machine itself is 9,383 raw / 2,897 Brotli bytes, replacing
the resource-only machine on that path. All sixteen files emitted by hello,
counter, products, draft and feed remain byte-identical. Release mutation pages
contain no development landing controls or request-log drains. The byte refusal is witnessed by a
one-byte growth seed through the same ratchet.

Twenty-three more emitted-artifact seeds cover parallel ordering and capacity,
reply retirement, refused assignment, stalled-head progress, gate cancellation,
continuation state, queue readmission, refresh failure clearing, reply validation,
failure fields, request policy, clock order, duplicate keys and automatic progress.
Each requires the original page to pass and the artifact to change before the
comparison can count a refusal. The extended Chrome seeds run hourly; all 28
behavioral seeds run hostlessly in the blocking suite.

An action reads the mutation's failure from its starting snapshot even after a
send statement. Failure clears when the send's turn commits. The action-status
fixture and seed hold that boundary.

## Notes publication

`apps/notes` publishes unchanged as the list document, one parameterized detail
shell and its authored not-found document. The list/detail pair selects the
existing route history, resource and mutation lowering. Generated nested frames
keep visit bindings distinct from list rows and conditional arms. The document
supplies the containing block for its percentage-height root.

`routes-publication/apps/notes` is no longer awaited. The route comparison drives
both the emitted hostless document and Chrome against the runner over nine
schedules and 72 checkpoints. It reads the slice's replies and the Apple drive's
eleven selected checkpoints, then covers edits, refused saves, forced refresh,
Back cancellation and a save reply after departure with the list reply later.
The comparison rejects four Notes-specific mutations. A save overwrites an
abandoned detail, a refresh is dropped, a detail request survives Back or
the detail ID differs from the URL. Page lifecycle comparisons
remain awaited; routed links and the separate gates subject have no listed disagreements.

Chrome also drives the release page at `/notes/1`. Before the detail arrives,
Save sends no PATCH. Clearing a draft while the read is pending sends an empty
title, and saving a loaded, unedited note sends the title the server returned.

`web/tests/notes-refusals.json` records the build refusals encountered in order.
`web/tests/notes-bytes/` bounds each production document in raw and Brotli
bytes. The authored not-found document answers 404 (LLP 1172.011 E3) and opens the
runner's state for its location, the not-found visit beneath the root.
Hello, counter, products, draft, feed, saves and routes retain byte-identical
production and development publications. This join adds no runtime module.

## Account sign-in

`web/tests/auth-cookie-opfs.test.mjs` drives the account runtime in Chromium and Firefox with its
seeds (hourly).

## Route histories

The route-history product (23 operations, words up to length four) runs against
the emitted publication through the one comparison, described in
`apps/web-fixture/routes/README.md`.

## Pressables and the keyboard

For `appearance="none"`, the emitter writes the 62-byte reset
`background:none;border:0;padding:0;font:inherit;color:inherit;` before
the authored styles.

The patch reads a layout marker at most once per qualifying element it visits and
sets it at most once per new qualifying element. The browser check counts
these operations with 8 and 64 retained rows and refuses a repeated write.

`web/tests/routes/keyboard.rs` judges every pressable in the notes publication
and the routes and saves fixtures, in six states. The runner and the scene give
the focus order, role, name, disabled flag and inertness. Hostless
(`keyboard-hostless.mjs`, blocking), HTML's focus and activation rules judge the
emitted elements. In Chrome (`keyboard-browser.mjs`, hourly), a plain page with
one native element per scene node records Tab order, Enter, Space and the
accessibility tree; the emitted page must record the same, and the plain page's
order must be the scene's. Both carriers check exactly which observations
change for each seed. The seeds take a pressable out of Tab order, reorder
focus with `tabindex`, leave an anchor clickable only by pointer, and let
a disabled pressable activate. Notes' documents grow 243 raw bytes (48 to
55 Brotli). Screenshots of the list, detail and not-found states at 390 and
1200 wide are byte-identical before and after.

## Arithmetic and refused turns

The refused-turn comparison (`tests/refusals.rs`) runs 211 programs through the
engine and the emitted development and release documents: 2,462 checkpoints
per carrier. The Chrome carrier also runs five seeded faults, for 216 runs and
2,530 checkpoints. `tests/support/refusals_numeric.rs` crosses `+`, `-`, `*`,
`/`, `%` and unary `-` with assignments, derives, text, keys, conditions and
request arguments. Division includes both infinities and NaN; remainder by
zero produces NaN. Presses and replies use the same observations. Three more
programs have only unreachable arithmetic and ship no arithmetic guard.

The product keeps the accepted arithmetic cases beside the refused ones.

Active pages preflight proposed numeric writes and dependent numeric derives
with the shared native `isFinite` predicate before changing state or text.
Resource pages with reachable arithmetic prepare their view and defer effects
until validation passes; an unsuccessful candidate restores slots and resource
records. Mutation pages use one shared finite-value guard, selected only by
reachable arithmetic. Numeric request arguments and arithmetic keys select their
checks separately. Default mutation delivery lands its continuation before
returning its verdict. The development control that explicitly defers landing
still permits clock-driven comparisons.

The finite-write measurement below uses raw and Brotli bytes at quality 11,
window 22. Current script and document ceilings are in the fixture records
under `ratchets/`, including `ratchets/counter.toml` and `ratchets/saves.toml`.

| Fixture | Document bytes |
|---|---|
| Hello | 286/118 → 286/118 |
| Counter | 973/356 → 1009/375 |
| Products | 1091/294 → 1091/294 |
| Storage | 962/278 → 962/278 |
| Light | 839/257 → 839/257 |
| Absent | 710/231 → 710/231 |
| Draft | 2696/703 → 2852/740 |
| Feed | 7695/2192 → 7695/2192 |
| Saves | 20999/5112 → 20999/5110 |
| Routes about | 27142/7370 → 27142/7366 |
| Routes root | 27136/7343 → 27136/7330 |
| Routes item | 27938/7419 → 27938/7418 |
| Routes empty | 27165/7339 → 27165/7372 |
| Notes 404 | 25452/7351 → 25124/7286 |
| Notes root | 24861/7240 → 24533/7184 |
| Notes detail | 25227/7305 → 24899/7252 |

The counter's temporary-value preflight costs 19 Brotli bytes; an array of
candidates costs 21 and a local alias for `Number.isFinite` costs 28. No custom
guard is duplicated at its arithmetic sites. Feed has no reachable arithmetic
and retains its complete document. Hello, both copies of hello, every products
document, the counter's script-free root and the ordinary script-free 404s
retain their bytes. Notes drops unused finite-value machinery. The only raised
route ceiling buys synchronous continuation verdicts: 33 Brotli bytes on the
empty route, with raw bytes unchanged.

The scalar shape-message difference remains named in `DIFFERENCES`. Adding its
articles costs 34 Brotli bytes on saves; five alternative expressions also fail
the under-10-byte limit across the measured documents. The three required
refusals are strict tests. Retained seeds omit derive validation, change text
after a refusal, report a refused continuation accepted, reuse a consumed reply
and release a refused turn's request. The automatic-progress seed disables the
landing boundary, which covers both direct delivery and scheduled progress.
The duplicate shape decoder and bytecode operand reader are removed. Counted
web source is 3,473 lines after formatting the changed Rust hunks, against
a ceiling of 3,473 in `pieces.toml`. Removing the duplicate decoder and operand
reader first brought the unformatted change to 3,299 lines; the 173-line net
ceiling increase buys the refusal preflight and transaction boundaries above.

## Publication checks

Published artifact hashes live in `web/tests/events-baseline/`, one file per app
with paths sorted inside each record. After merging page changes, regenerate
them on the merged tree with:

```sh
EXACT_BLESS=1 cargo test -p exact-static-web --test events events_unchanged_pages_keep_all_main_artifacts
```

The owning test builds every listed app and records the complete publication,
including non-HTML artifacts. Without `EXACT_BLESS=1`, added, removed and changed
artifacts fail with their page path and that command. The clock, node, route and
source hash copies are redundant and removed. `notes-bytes/`,
`routes-bytes/` and `sources-spent/` remain independent size ceilings;
blessing hashes never raises them.

The mechanism records in `tests/mechanisms/` declare each selected web
mechanism, its selection site and its smallest app. It generates every single
and unordered pair, requires zero findings for publication, and admits a
refused pair only through its named unsupported rule. The Chrome reader compares
each published half with its standalone value and refuses page errors. Seeds
remove a half, change a value, break startup, remove fragment selection, omit an
edge callback and corrupt indexed instance keys. Coverage seeds remove or repeat
a publication at 8 and 64 mechanisms. The publish check is hourly: 60 mechanisms
make 1,770 pairs and 1,830 publication attempts, exceeding the blocking budget.
The existing hourly turn browser unit imports the matrix and modal checks.

```sh
cargo test -p exact-static-web --test mechanism_matrix -- --nocapture
CHROME_NO_SANDBOX=1 bun test web/tests/turn-browser.test.mjs
```

`tests/text-seams.md` inventories text hooks, their other writers and remaining
risks. Turn publication has separate named validation, command preparation and
command release points. Its order is derive validation, view preparation,
command preparation, commit, then effect release. Scalar visit handlers receive
their turn directly as they are emitted, so additional handlers cannot break a
page-wide text match. Indexed instance keys also emit their parent identity
directly. Fragment selection follows the initializers of slots read by a link;
only a page selecting multi-event attachment and list edges adds its edge
callback field.

## Request bodies

The request comparison holds raw body strings against the runner and an explicit
number-text reference. Chrome sends them to a local typed server that refuses a
float-spelled Int, wrong scalar kinds and wrong list element kinds. Retained
mutations restore the float spelling and excess numeric formatting. The cost law
is one numeric format per numeric leaf of each constructed request, independent
of retained state: an N-element numeric list and one scalar cost N+1 formats.
The check uses N=8 and 64, each with 8 and 512 retained values; Chrome also checks
the real transport's three-leaf request. The native writer visits every JSON
node once: N array elements beside one scalar cost N+3 visits (11 and 67).
Repeated traversal is refused even when its extra output is discarded. Native
counters compile only in tests; browser counters exist only in test documents.

## Viewport

The cost law counts turns, generated binding evaluations, row construction and
real DOM mutation primitives in release and development test publications.
At 8 and 64 retained rows, each of two size crossings costs one turn, two
viewport binding evaluations, one text write and zero row visits. On a settled
document, an unchanged resize costs one read of each selected layout dimension
and makes zero row projections or key evaluations. Idle frames cost zero. A shared document samples each
selected fact at most once per event frame and delivers changed declarations
once in one turn. Only their dependent bindings are evaluated, with at most one
write per binding. Posture notifications mark the watcher dirty, with one native
posture read in the next carrier frame. Development patch visits and DOM scans are at most twelve
per crossing. A refused class attempts once, preserves every published observation,
and visits zero retained rows before repair. Timings accompany the counts;
per-frame sampling, a row walk, duplicate turns and extra writes are refused.
Release output contains none of these counters.

Insets, the keyboard and segment rectangles each need their own slice.
An embedded mount needs measurement with no layout feedback.
Pure display branches on static arms can lower to @media on one DOM.

A host's foreign siblings keep their position before retained list ranges.
The patch cursor skips those siblings without enumerating retained rows. At
8 and 64 rows, crossing both comparisons beside one foreign sibling costs one
turn, two binding evaluations, two text writes and zero row visits.
The DOM scan bound is 2S + F per turn: S owned sibling slots in changed parents
and F foreign siblings, with an unchanged list counted as one slot. S is five
in the resize fixture and seven beside the scalar editor; F is zero or one.

## Lexical span during activation

An inline activation keeps a session's declarations together. The routed view,
keyed rows, conditional and match arms, and retained record factories call named
siblings. A record factory receives the shared shape environment: the values
that determine cache validity, followed by the lexical items and indices. The
instance key is passed separately. Slot and resource reads still happen when
their body runs. A cache hit has the named factory available without creating a
callback. Keyed lists use this lowering on transactional non-routed pages as
well. Expression lowering records the helper dependencies for the publication.

For S UTF-8 bytes in the release activation script, the sum of all parsed function
body spans is at most 2.25S on the public start-up and routed fixtures. Counting
each span includes repeated traversal of descendant source. The start-up script
has equal executable bytes, body count and exposure at 8 and 64 authored rows.
The parser also reports each body's bytes exclusive of nested bodies. A seeded
additional pair of enclosing calls in the activation script of a guarded route
is refused by the same bound. A paired cold
reading uses the existing mobile profile and reports both the activation's
evaluation and the main-thread task that contains it.

## Independent records

Independent records live in directories with one file per fixture, app or mechanism.
A lane adds a file for a new key and edits only the files whose records change.
JSON filenames escape percent as %25 and slash as %2F; each file wraps one key.
Recorders sort keys, append one newline, omit timestamps and write only keys they run.
Readers load each directory and refuse missing known keys and files for unknown keys.
Ratchet checks name their known records through compiler-checked file references.
Mechanism files retain their order field so emitted fixture identities stay stable.
Independent Rust mechanism rows use these data files in the existing matrix test.
The gate selects directories with the same input scope as the corresponding records.
Changing record storage preserves every value and every published app and fixture byte.
After merging, run `EXACT_BLESS=1 cargo test -p exact-static-web --test events events_unchanged_pages_keep_all_main_artifacts`; it writes only the keys your change touches.

## Box shadows

`tests/shadow-browser.test.mjs`, included by the style browser check, compares
all shadow fields with the runner in light and dark, before activation, after
a state write and after rebuilding. A refused numeric write preserves the
accepted shadow. The retained wrong-blur seed fails on blur; removing the
scheme declaration fails on dark colour. Hook mutations refuse missing and
duplicate anchors before they can count as behavioral refusals.

For one shadow input, the existing binder evaluates one style binding, makes
one turn and one native attribute write. With N directly adjacent retained
rows it enumerates N rows and patches N+3 rows; this slice does not remove that
existing retained-state work. The bound is checked at N=8 and 64, for two
successive changes in release and development, with time beside the counts.
An eight-write seed fails the same law while retaining the right visible value.
No counters enter the released publication.

Complete release document and script bytes are recorded independently in
`ratchets/shadow_constant.toml` and `ratchets/shadow_live.toml`:

```sh
EXACT_SHADOW_RECORD=1 cargo test -p exact-static-web --test shadow shadow_bytes_and_helpers -- --nocapture
```

The acceptance holds each raw and Brotli ceiling independently with a one-byte
boundary and a changed publication. The runtime comparison uses one event on
a shadow and one event on a native checkbox. The complete home route and
hello documents have byte checks in development and release.
