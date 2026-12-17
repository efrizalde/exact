# Web emitter

See the [website guide](AUTHORING.md) to build an app with the installed `exact` tool. Run the examples below through Cargo when working on this checkout.

`exact-static-web` compiles Contract with the compiler library, boots each
literal build route in the runner, and projects its settled nodes to HTML.
The browser owns layout. No kernel geometry enters the output. Static release
routes ship no script except for the focus helper on applicable tab lists
(LLP 1172.011 E6). The element, property and style tables state what can publish and name
unsupported rows before publication. The counter entry adds
only its reachable scalar state, action parameters and text/value bindings.

```sh
cargo run -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/hello --dev --json
cargo run -p exact-cli --bin exact -- --static-web build apps/web-fixture/counter --out target/site/counter --json
cargo run -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/left --fragment left --json
```

The output destination must be new. A build stages all its files beside that
destination and renames the complete directory into place. An existing path
is refused, so a failed build cannot erase a served site or unrelated files.
`/` becomes `index.html`; a literal route `/about` becomes `about/index.html`.
Unknown URLs use the emitted `404.html`, under the static host's 404 convention.
An authored `notfound render=build` route is settled at an unmatched URL and
rendered into that file. Its view must pass the same admission and projection
checks as other routes. The built-in document is used when no not-found route
is declared.

`--fragment left` writes content for an existing element with `id="left"`.
Insert `index.html` inside that element. The fragment emits no ids, head or
document shell. Its host typography is scoped with `@scope (#left)`. Authored
styles belong to the emitted elements. A second mount gets a different root
id; `tests/two-copies.html` is the embedding fixture.

The manifest supplies `name` and optional `lang` (English when absent).
The compiler also requires its normal `app.id` and `app.name`. The document
leaves colour scheme to the browser and uses system typography. The empty
data favicon prevents a second network request without shipping an icon.

For a badge pinned to a picture or two overlapping items that both set the size, see the
[corner overlay and one-cell grid recipes](../contract/reference/docs/recipes/corner-overlay.md).

Give each height-drag target a quoted `id` and an inline `height`
bound to numeric state. Omit `transition` to settle immediately. To animate,
write a CSS transition or select one with a binding such as
`transition=(animated ? "height 160ms ease" : "none")`. The publisher checks
each choice and uses the one active when the handle releases.
Place the handle inside the target, with `heightDragFor` set to the same quoted
id and `heightrelease` set to an action of `(height: number, velocity: number)`.
A handle in a keyed row or route visit operates on its own mounted ancestor. Each
target uses its own transition. Removing a row cancels its active drag.

The target defaults to border-box sizing. Explicit content-box sizing disables
the drag. A shared iOS and web sheet can use immediate settling or a timed
transition such as `transition="height 250ms ease-out"`. See the
[shared style and photo handle examples](../apple/README.md#styles-and-handles-shared-with-web).
In a tab’s stack, bind the pane’s `navigationKey` to the visit ID. The route root
binds its own `navigationKey` to the active visit, and its `navigationBack`
names the Back control’s ID. By default
the handle reserves vertical motion and allows horizontal pan and pinch zoom.

A primary pointer with the main button takes over after more than four CSS
pixels of predominantly vertical movement. The browser applies min-height and
max-height to the dragged height. A tap can still press the surrounding
control. A recognized drag consumes its click. Pointer cancellation, mouse
movement without a button, capture loss, or an ineligible handle or target
ends the contact. Cancellation settles to the bound height with zero velocity and delivers no
release.

At pointer-up, the web reads the displayed height and adds it to the velocity
samples. The release carries that height and velocity in CSS pixels per second.
Positive velocity increases height. The velocity is a recency-weighted
regression over up to 16 samples in the last 100 ms. The `heightrelease` turn
runs synchronously in the pointer-up task. The settle starts in that task from
the displayed release height, with the measured velocity, toward the height
the turn committed. When the turn refuses or keeps the same value, the settle
returns to the existing bound height. A timed transition uses its declared
easing. A spring uses the release velocity. The holder suspends the height
transition during contact and restores it in the release task. Other properties
keep their own transitions.

Timed declarations use CSS property names, durations, easing and delays.
The last matching declaration governs. A property without a single projected
animatable CSS value is refused by name. An unconditional author declaration
keeps its timing under a reduced-motion preference, as it does in the motion
engine.

A spring from rest is a damped harmonic oscillator over a unit displacement. The
duration is the first 240 Hz sample where displacement and speed are both below
0.001 in magnitude, capped at 10 seconds. The build emits CSS `linear()` stops.
It spaces them so the acceleration bound gives at most 0.5 CSS pixels of
interpolation error over 400 pixels of travel, with a last stop at the exact
destination. A curve requiring more than 8,192 segments is refused.

A height release uses the same oscillator with the displayed displacement and
measured velocity in CSS pixels. Only a document with a spring on a potential
height-drag target includes the sampler. It starts one Web Animation with at
most 2,401 keyframes and makes zero script writes per animation frame. A new
contact takes over the height currently shown. A later write to the bound height
restarts the settle from the displayed height with zero velocity. [CSS Transitions Level 1](https://www.w3.org/TR/css-transitions-1/), [CSS Easing Level 2](https://www.w3.org/TR/css-easing-2/#the-linear-easing-function), [Web Animations Level 1](https://www.w3.org/TR/web-animations-1/)

## Deployment

Publish content-hashed files before publishing documents that reference them.
Keep each hash available while any document that references it can still be
served, including from a cache. An older document otherwise points to a file
it can no longer load.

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
come from `exact-diag` findings. Each artifact has its raw bytes and SHA-256
revision; `result.files` adds raw and Brotli sizes by filename. The builder measures Brotli at quality 11 and window 22. Tests measure the
same files with the `brotli` dev dependency.

`receipt.input.inputs_sha256` hashes length-delimited source names and
contents, the manifest, encoded plan and content-affecting build options.
An unresolved graph or an input outside the app directory is refused.
The output directory does not affect this hash.

A development build writes `provenance.json`, unreferenced by the page.
`why(site, "/#0")` returns hello's declaration. Paths are route URL, `#`,
then zero-based child indices from the route root. Each element's place is
its declaration's whole range, from the compiler's node map: byte offsets and
the line and column at both ends, from its first token through its last, its
children included, on one line or several. A Studio edit replaces exactly
that text, and an inspector highlights it. Release output omits the table and the development inspection surface.

## Grouped lists

Contract's grouped sheet supplies the section and action layout. Publication
reads its neutral metrics for `inset-grouped`, `grouped` and `plain`. Authored
styles take precedence. Each document carries the sheet for the list sites
it can render. The development session can open any declared route in place.
A list-free development page may carry the grouped sheet needed for an in-place open.
A row background draws the one-pixel separator from the
leading content edge to the trailing padding edge. A shown unsized leading
symbol moves the line to the title's edge using the row's fixed column gap.
Publication refuses a bound or themed gap as `groupedListSeparatorGap`.
Give the row a literal column gap or an authored bottom edge.
Inset cards use the browser's surface curve when it is available. The last
shown row and cardless sections have no separator. An authored bottom edge
or background image owns that row's edge. An authored top edge owns the edge above its row.
An inset card with hidden rows keeps its border. An empty card has no border.

A card can contain any number of hidden rows when the next shown row has no
authored top edge. The selectors can reach an authored top edge across zero,
one or two hidden rows. Publication refuses `groupedListNextShownEdge` if
three or more potentially hidden rows can lie between a separating row and
an authored top edge. Give the edge to the row above, or show the rows in a
separate section. Keyed additions, removals and display changes use the same
stylesheet as the first paint. Publication refuses
`groupedListMediaVisibility` when a pointer media rule can hide a row.
Move the pointer condition to a separate section. A raster image that needs
a separator receives `groupedListReplacedRow`. Wrap the image in a row.
`groupedListSeparatorPadding` asks for a fixed bottom inset when a separator
would need to follow a changing or percentage bottom inset.

Release includes baked Markdown row data only in documents that can mount the reader, and development ships the plan's reader data once in each document.

Reader documents block workers by default. An app that declares `app-sources`
can set `web_source_worker` to a module name such as `sqlite.mjs`. The
publisher checks that `modules/web` supplies the named file. The recorded
policy allows workers from the same origin. This grant covers the origin,
so only use it with trusted app code and assets.

## Element references

The publisher resolves ARIA and native button ID references against the plan.
A reference can name one unconditional target or a target in its own keyed row.
Each constant result of an admitted finite reference must name a target.
A button inside its own dialog may also use the same constant string template
as the dialog's ID. The compiler expands the component's arguments at each
call. Give each copy its own constant ID, free of collisions with other
declarations. The browser receives the authored ID and handles the command.
An alert's implicit label uses the ID of its own title.

Outside grouped lists, a button's `destructive=true` selects the system-red
role from the kernel's neutral column. The document selects the rule for
buttons that can use it. An authored button color supplies its own ink.

## Refusals

| Id | What must change |
|---|---|
| `web.static-required`: active lowering | Use a supported operation or add a lowering for the expression named in the diagnostic (LLP 1172.011 step 3). |
| `web.static-required`: effects | For a build-time resource snapshot, declare its answers in app.json and keep its inputs independent of handler-written state. Use a supported live resource or deadline when the inputs can change. For an unsupported effect, use the alternative named in the diagnostic. |
| `web.static-required`: URL inputs | Declare finite `web.url_states` for build-time query snapshots. Live URL bindings can read queries and fragments at activation. |
| `web.static-required`: element projection | Use an admitted element or property, or add a disposition to its projection table (LLP 1172.011 step 3). |
| `web.static-required`: style projection | Use an admitted style and value form, or add a disposition to the style table (LLP 1172.011 step 3). |
| `web.static-required`: settlement and provenance | Repair a runner settlement failure or restore a node's plan site and compiler source range before projection. |
| `web.static-required`: route enumeration | Declare supported build routes. A parameterized route can publish to a host configured to match patterns (LLP 1172.011 E14). |
| `web.repeated-active-site` | For a repeated active site without per-instance lowering, move the named site outside its loop. Routed and live-resource rows can use keyed instances. The refusal carries the active site’s source range. |
| `web.credential-in-address` | Give password, payment card and one-time-code fields their own actions and slots. Send them in request bodies and keep them out of route addresses, request URLs and URL-valued node properties. The refusal points to both the address and the credential field. |
| `web.input-invalid` | Give every declared snapshot URL a matching route pattern besides notfound. Repair malformed JSON, a missing name, invalid lang, Contract source, unresolved source graph, an input outside the app tree or duplicate route output. Restore source text needed for development provenance. |
| `web.environment`: inputs | Supply an existing readable app, manifest and source inputs. |
| `web.environment`: output | Choose a new destination; restore parent-directory write access or disk space for staging, artifact writes and publication. Correct a system clock before the Unix epoch. |
| `web.environment`: measurement | Restore Brotli measurement as named by the failing step. |
| `web.environment`: provenance encoding | Rebuild if development-table serialization fails. |
| `web.rust-bake-type` | Match the Rust answer's field names and order to its declared shapes, and supply values of the declared types. |
| `web.usage` | Use `exact --static-web build APP --out DIRECTORY`. Start fragment ids with an ASCII letter or `_`, then use ASCII letters, digits, `_` or `-`. |

Requirement refusals carry their declaration or dependent node's compiler
range. Tables without a mapped declaration or dependent node carry no range.
An unrelated node's range is never substituted.

These records use `exact-diag`. Their ids are declared once in this crate
pending admission by the diagnostic catalogue's owner. The Exact executable
provides the builder through its `--static-web` mode.

For web publication, a Rust query whose answer type contains records returns
`Value::record(vec![orders, answer])`. `orders` is a `Value::List` with one list
of field-name strings per record in the answer type. List the enclosing record
first, then follow its fields in order. Follow a list or option's element type
once, including for an empty list or `none`. Use the order in which the Rust
query constructs its positional values. The bake checks these names before it
passes the original value to the runner.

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

Only instantiated nodes supply roots. Press bodies determine the state that
can change, and only text bindings reading that state are printed. Unused
actions and other routes ship no code. Static nodes have no activation marker.
Each mount's script captures its own slots and its parent root; selectors stay
inside that root. A press writes the existing text node's data. Activation
creates no replacement DOM and does not rewrite initial text.

The counter's one document is held at 1,009 raw and 375 Brotli bytes. Its script
payload is held at 260 raw and 150 Brotli bytes (`ratchets/counter.toml`). Each
press stops propagation at its innermost handler, matching the engine. Hello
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

`apps/web-fixture/products` keeps the product list and filters, excluding cart
and detail. It uses E3's build-time mode: `app.json` declares the finite
`web.url_states` and `web.snapshots`, mapping request URLs to response files.
The runner boots each URL, consumes the declared GET replies and evaluates the
plan's filter and keyed loop. Invalid, missing or repeated requests refuse the
build. Snapshot bytes participate in the receipt's input hash. The browser supplies fragments to live URL bindings after the build-time snapshot.

`routes.json` maps each complete URL, including its query, to its emitted file.
A static host must use this mapping when selecting a document and serve the
emitted 404 for unknown states. The browser fetches only the selected document;
it does not fetch this map or the snapshot data. Per-request rendering is outside
this pass, because the row's finite states and fixed data are known at build.

Links use the router's canonical spelling of their settled plan href. A link
outside the emitted URL set is refused at its source range. Fragment links are refused by `web.static-required` before canonicalization.
Fragment support needs router-encoded fragment preservation, projected target
identities, and a navigation/anchor agreement test including Back.
The native navigation
action is admitted only when its body is exactly `nav = push(nav, url)` and the
press argument is exactly the href expression and the element table projects it
to an anchor. A matching press on a view or button is refused. The root's Navigate relay has the
same body. The browser owns document navigation and Back; neither handler ships.
The native root's identity and empty Back metadata need no HTML attribute.

The shared `products/slice.toml` runs through the interim engine and Chrome:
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

Contract currently reads query values with `searchParam` and constructs link
expressions from `path`; typed query constructors from the location model are
not connected to this compiler interface. That admission belongs to the compiler
lane. This emitter neither invents a second query codec nor claims typed query
validation. The shared engine steps check the current URL behaviour.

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

`engine/api::Event::Text` carries committed text. The platform owns marked text
(LLP 1177 §2 item 4): compositionstart takes ownership, composing input does not
invoke an action, and compositionend invokes it with the final value. A trailing
input reconciles bindings without invoking the action again. The next beforeinput
or compositionstart begins a new edit. Value projections preserve marked text.
After every action the field reconciles with its binding, including bindings whose
state the action never writes. Value and text setters run only when their values
differ, so an unchanged assignment makes no DOM write. Event adaptation is
platform glue; action bodies and binding expressions are printed from the plan.

The sixteen committed checkpoints in `draft/slice.toml` run through
`exact-engine-slice` over the interim and Chrome. Chrome uses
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

### Focus commands and textareas

`focus(id)` looks up the target inside the owning mount after the turn
accepts its DOM and route writes. A target in the caller's keyed row takes
precedence. Otherwise the id must name a single mounted target. Publication
refuses known ambiguity. Development warns once with the id and reason
when the target is missing, outside the mount, ambiguous, inert or inside
an `aria-hidden` subtree. Disabled and unrendered controls follow the
browser's native focus rules. The browser also controls scrolling and the
focus ring.

`selectText(id)` uses the same mount and keyed row lookup as `focus(id)`.
Call it from a focus action to select the current contents of an input or
textarea once. A later click can position the caret. For decimal editing
in browsers that limit selection on number inputs, use `type="text"` with
`inputmode="decimal"` and parse the entered text in the app.

`blur()` releases the current focus inside the mount, and `blur(id)`
releases it if the active element has that id. Focus, blur and dialog
commands run in source order in the accepted turn's task. Native focus and
blur handlers run in browser order. Commands queued by a refused turn have
no effect.

A button with `retainFocus=true` cancels the pointer-down default on the
button and its noneditable content. Mouse and touch can press it while the
editor keeps focus and its selection. The button remains in its authored
Tab order and responds to Enter and Space when focused.

A plain `textarea` bakes its initial value as text and uses the text
control's value, input, focus and blur paths. While a composition is open,
the browser owns the marked text and selection. The app hears edits through
the input door, and a pending projection waits for composition to end.
A model rewrite in a focused textarea replaces the changed span and carries
the selection through it. Back into a recreated document offers the native
textarea's restored value to its input handler. These helpers are selected
from the plan.

## Asynchronous list resources

`apps/web-fixture/feed` declares one source and two resources. The first shows
an empty list and count at first paint and has a Refresh button. The second
is gated by a toggled state. Both expose pending, failed and failure code.
The first document already contains the placeholder, count zero and pending
state; it needs no response to paint. The inline script releases the first
request, adopts the document nodes and updates list rows by their declared key.
No scene, engine or loader code ships. Pages with no live resource include none
of the resource runtime. Build snapshots keep their document-only path.

`src/resource.rs` prints the reached view, handler bodies, gates, shape decoder
and declared request records from the plan. This slice admits unseeded list
resources with an empty placeholder, nonpersisted scalar literal state, scalar
record fields, constant string
source arguments, presses with scalar arguments and one assignment or refresh, keyed
loops and failure-code option matches. Non-scalar text, non-list lengths and
other failure fields need additional lowering. Unreached state, actions and sources are omitted; reached state uses dense names
so inserting an unused declaration preserves the output bytes. Source headers,
request bodies and JSON pointers,
routes, mutations and other operators are refused before publication.

`src/resource.js` keeps at most the last 64 entries of each diagnostic list.
Use a capability's ticket for its identity, as positions in the list change.
The request table holds capability keys weakly. A caller that retained a
capability can still check a duplicate or late reply after it leaves the list.

Each issued capability is a frozen, session-local object carrying session,
generation, owner, ticket and one-shot kind. Metadata alone is not authority.
One door validates identity and status before changing a resource. It returns
Accepted, Cancelled, Consumed, UnknownCapability or WrongSession. Only Accepted
changes resource state. Refresh cancels prior pending authority; a closed gate
also clears failure and pending state while preserving the last value. Each
capability owns an AbortController. Cancellation aborts that request; every
fetch outcome, including abort and network rejection, calls the same door.
Abort maps to Refused because Reply's failure vocabulary has no separate abort
kind. Status and JSON decoding yield error; shape refusal yields shape.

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
Engine::deliver over the interim. After every event the comparison checks texts,
released work, cancellations and every delivery verdict, including aborts.
Retained keyed rows keep DOM identity when replies change order. Equal keys
carry a per-key ordinal, so every duplicate is removed by an empty reply.
Gate status settles to a fixed point before requests receive capabilities;
releases follow declaration order. Refresh checks its gate before issuing work.
Explicit refresh uses `cache: "reload"`; initial and gate-opened requests use
the default mode. The interim engine currently marks gate-opened work forced.
The literal comparison reports that discrepancy without normalizing it.

Mutations accept cancelled work, accept duplicates, let an old refresh overwrite
a newer reply, skip transport abort, lose Timeout's kind, retain failure after
a gate closes, or replace retained keyed nodes. Each is refused by the same
comparison using a schedule selected from the generated domain. Raw closure and
script seeds exceed their ceilings by one byte; census seeds omit a live
resource and a resource-dependent binding.

## Active keyed rows

A live resource row may carry a press handler. Its action arguments come from
the row's current item. Child nodes retain their plan arm during projection.
The keyed patch preserves a surviving row's DOM identity and updates its handler.
A saved callback goes through the row's door: after removal it returns Dropped
without running the action. The callback reads the row's current handler.
Plans without a repeated handler retain their existing script bytes.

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
Match-in-loop is currently refused at build with `resource LoadItem lowering`;
the product checks that refusal, while loop-in-match runs through Chrome.

A resource's prior gate state distinguishes first evaluation from waking.
The state is absent before its first settlement, false after a closed gate,
and true after an open gate. An initially open ask is unforced. Opening a
previously closed gate is forced, including a gate closed at boot: the engine
records that resource as asleep even before its first network request.
Explicit refresh of an open resource is forced. The carrier uses reload for
forced requests and default mode otherwise. The forced flag is compared literally.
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

The runner reconciles after a failed or rolled-back mutation write when no
other pending write shows in the refreshed resource (`runner/src/runner/writes.rs`
lines 200–235). That is a forced request even though the answer did not land;
the comparison follows it. Slot writes are buffered until the action finishes
(`runner/src/vm.rs` lines 859 and 1190), so both sends in one action capture the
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
send statement (`runner/src/vm.rs` lines 1041–1070). Failure clears when the
send's turn commits. The action-status fixture and seed hold that boundary.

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
The same comparison rejects four mutations injected into the emitted documents:
an abandoned detail overwritten by a save, a dropped refresh, a detail request
kept after Back and a URL/detail identity mismatch. Page lifecycle comparisons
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

An app whose `app.json` gives `auth.web` (`kind: "cookie-session"` with
same-origin `session`, `signIn` and `signOut` paths, beside a valid
`auth.issuer`) publishes `exactAccount()`, `exactSignIn()` and `exactSignOut()`
for a page without routes (LLP 1172.009 E5, E15). A backend on the page's origin
holds the tokens and sets an `HttpOnly` session cookie; the page asks `session`
for the public account record with `cache: 'no-store'`, posts to `signIn` and
`signOut` with an `X-Exact-Account` header, and sends every request with
`credentials: 'same-origin'`. A sign-in that answers `ok` may name a `location`
the browser opens, only on the page's origin or the issuer's. Any page that
declares web sign-in carries the account runtime, one that only reads the
account or only signs out included. A change of login, in this tab or another,
fences at once: readers show signed out, account-scoped answers and sends are
put back, requests in flight are dropped and the partition closes; those
sources are asked again only once the session confirms the login. Each
signed-in account opens its own origin private file system directory,
`account-` and a SHA-256 prefix of the app, the configured issuer and the
subject, reached through the root's `exactAccount` handle (`partition`, `list`,
`read`, `write`). A listing or read checks the login again after its I/O, a
write is staged, moved into place only while the login holds and checked again
once in place, and a directory that cannot open reports storage unavailable. A
tab whose sign-out is in flight hears no other tab, asks no session and sends
no account-scoped request until it settles. Tabs tell each other on a channel
named for the app and the configured issuer. A sign-in continues only at an
HTTPS or loopback HTTP URL on the page's or the issuer's origin. A snapshot
publication of an account page is refused like a routed one. An endpoint off the
page's origin, a `{secret:…}` header, routes, split regions and `keep` are
refused at build. Every other page carries none of this runtime.
`web/tests/auth-cookie-opfs.test.mjs` drives it in Chromium and Firefox with its
seeds (hourly).

## Route histories

The route-history product (23 operations, words up to length four) runs against
the emitted publication through the one comparison, described in
`apps/web-fixture/routes/README.md`. The routed page keeps the runner's list of
visits ahead by the runner's rule (`runner/src/runner/history.rs`): Forward goes
to the nearest, a push to it traverses forward, and Forward with nothing ahead
changes nothing. A retired request's abort completes through the door as
Cancelled. A literal route segment is printed in the spelling of the engine's
path serializer. A stateless routed document ships script only where its URL
can differ from the one the build settled. A resource holds its declared
placeholder until its reply. A link in a routed page is refused at its href.

A browser reload opens the current URL in a fresh app session because the new
document initializes transient app state and starts its resource requests
(LLP 1172.011 E15). Compatible visit history comes from the browser's entries,
including visit slots on scalar routes (LLP 1172.007 E3 and E4).

## Authored data attributes

Declare each `data-*` word in the manifest's `data` list. Contract accepts
lowercase words separated by hyphens. The web also reserves the names it
uses for browser bookkeeping, including `data-k` and the route markers.
Strings, enum values, numbers and booleans print as HTML attribute text.
An absent option removes its attribute; an empty string leaves it present.
A live binding writes only when the attribute's presented value changes.
On a route published through `web.url_states`, every data attribute must
have a constant value. Make the value constant there or remove that
route from `web.url_states` to use a live binding.

## Access hatches

When the manifest lists a hatch's adapters only for other hosts, the web
publishes the element's authored tag, properties and children. A hatch
that lists the web needs a web adapter and the static publisher refuses
it by name. Native adapter property rows stay with their adapter. Authored
data attributes on the same element still appear in the document.

## Pressables and the keyboard

A pressable is the platform's button (LLP 1172.023.000 §1: Pressable, role
`button`, pressable and focusable). Both the static projection and the live
templates emit `<button type="button">`; one with a destination stays an
anchor. `appearance="none"` removes the look, not the behaviour: the 62-byte
reset `background:none;border:0;padding:0;font:inherit;color:inherit;` precedes
the authored styles, so Tab, Enter, Space, focus and the button role are the
browser's. A constant `disabled` is the `disabled` attribute; a computed one is
refused. A covered entry's content is `inert`, as the scene reads it: its
navigation key differs from its outlet's. Only documents with entries carry the
patch's `inert` assignment.

The reset stylesheet supplies zero block margins to promoted headings and
content-box sizing to pressable buttons that need those defaults. Each rule
is selected by emitted nodes and live templates. A fully authored margin
or an authored box-sizing row needs no marker for that property. The patch
reads a layout marker at most once per qualifying element it visits and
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

The refused-turn comparison (`tests/refusals.rs`) runs 211 programs through the
engine and the emitted development and release documents: 2,462 checkpoints
per carrier. The Chrome carrier also runs five seeded faults, for 216 runs and
2,530 checkpoints. `tests/support/refusals_numeric.rs` crosses `+`, `-`, `*`,
`/`, `%` and unary `-` with assignments, derives, text, keys, conditions and
request arguments. Division includes both infinities and NaN; remainder by
zero produces NaN. Presses and replies use the same observations. Three more
programs have only unreachable arithmetic and ship no arithmetic guard.

Arithmetic is not itself a refusal. The engine validates numeric state writes,
numeric derives, keys and request arguments; those consumers refuse NaN and
both infinities. A raw arithmetic value converted to text can print `Infinity`,
`-Infinity` or `NaN`; equality in a condition uses IEEE numeric equality. The
product keeps these accepted cases beside the refused ones. A refused resource
reply keeps its old rows, finishes pending and reports failure. A refused
continuation is spent, and its delivery returns `CommitRefused`.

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

Declared request bodies use JavaScript finite-number text on web and native
hosts: `24`, `24.5`, `0` for negative zero, fixed decimal below `1e21` down to
`1e-6`, and exponents outside that range. Large numbers carry the rounded IEEE
double value. Request keys remain sorted and `none` remains `null`, including
inside records and lists. URL placeholders and argument headers use the same
number text. The request-only native writer calls the existing number formatter;
the general seam JSON codec retains its format.

A `graphql` source posts `{"query": <document>, "variables": <arguments>}`, the
bytes the runner sends. A reply whose `errors` list is not empty fails the read
or the write, whatever its status and `data`: the first error's `message` is the
failure's message after the source's name, and its `extensions.code`, when a
string, is the reason
([GraphQL response format](https://spec.graphql.org/October2021/#sec-Response-Format)).
A page with a GraphQL read runs the transactional turn. The document's
operation is not parsed or named here: it holds one operation, and a mutation
named by a `resource` is sent as written.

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

A standalone document can read `width`, `height`, `pointer`, `devicePosture`,
`horizontalViewportSegments` and `verticalViewportSegments` from `exactViewport()`.
`accessibilityTextSize: bool` is always false. Browsers have no native text size categories.
`arrangementAvailable: bool` is false. Use the authored pane layout in a browser.
`screenReader: string` is always `"unknown"`. A browser document does not
report whether a screen reader is running.
The baked size is 390 × 844 CSS pixels, from the runner's default viewport.
A read of `prefersReducedMotion: bool` follows the browser’s
`(prefers-reduced-motion: reduce)` media query. Contract’s
`when env.reducedMotion` reads the same preference. Changing it updates
mounted consumers. A page with no read installs no preference listener.

The baked posture and segment counts are `continuous`, 1 and 1. Browsers
without posture or segment primitives report those same undivided viewport facts.
Posture follows the Device Posture API or the `device-posture` media feature.
Segment counts follow the columns and rows in `window.viewport.segments` or the
corresponding viewport segment media features. A document selects readers from
the union of its viewport reads. A component mounted in several places shares
its declaration's answer across those copies. Each declaration keeps its shape.
A coalesced frame samples the union once. When the sample changes, the carrier
projects its facts into the enabled declarations' shapes.
A new copy starts with the current document facts and removal leaves the
document readers available until the document retires. A viewport with the
rectangle API alone checks its segment
counts on resize, including when the API starts with a null answer. On restore
from the back-forward cache the active watchers refresh before the carrier
samples the resource.
Activation carries the runner's settled resource values, including dormant
placeholders, so adoption reproduces the snapshot before the first measured
observation enters through the subscription door.

Before the mount, a small script compares viewport facts read by mounted
bodies, their state initializers and active membership expressions with their
baked answers. Membership includes active regions with no rendered descendants.
The guard includes resource gates reached through derives and other resources.
CSS still answers pointer style selections, and the guard watches pointer answers used as text.
If a viewport change opens such a gate, the guard hides the dormant snapshot until
activation settles the current value. A fact used only in constant comparisons
is compared by those answers. A whole-value read compares the fact itself.
The carrier keys each delivery by the reads of its declaration.
A shared fact change can update a declaration that reads the whole value while
leaving a comparison-only declaration undelivered when its answers stay equal.
An opening gate or explicit refresh stages its observation and key with the row's turn.
A committed refresh reconciles with the next frame even if the platform returns
to its last sampled facts.
Adoption names the baked DOM. Viewport-dependent state starts from the first
accepted observation and keeps its value on later viewport changes.
The screen-only rule uses visibility:hidden and preserves the snapshot's box. Its
style lives in the head, outside the patcher's children. The first turn's return,
an activation error, or a 1,000 ms timer removes the rule. Without script and in
print the snapshot remains visible. Equal answers show the snapshot immediately.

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

## Lengths and insets

Dimension properties read the kernel's length grammar, including percentages,
`calc()`, `min()`, `max()`, `clamp()` and `env()`. The browser resolves the
printed CSS against its own geometry. Indexed `viewport-segment-*` variables
keep their CSS names and indices.

Exact's corner-safe-area, layout-margin and readable-content variables,
including the corner variants of layout margins and readable content, read
the browser's `env(safe-area-inset-*)` for the named edge. This is the kernel's
fallback on a host that supplies safe-area insets without separate regions.

A document that reads a local inset defines all four
`--exact-safe-area-inset-*` properties from the browser's corresponding
`env(safe-area-inset-*)` values. An embedded publication defines them on its
root. Authored content-owner overrides are refused by custom property name.

A bound length can choose between finite string alternatives and interpolate
them into a calculation. Shared Boolean tests keep the same value throughout
the interpolation. With K distinct tests, at most 2^K alternatives reach the
length grammar, and each distinct reachable string is checked once.
The publisher keeps up to 16 distinct numeric stops for a bound length.
Offsets, box dimensions, flex basis, flex factors and scale can also read
continuous numbers. Offsets and scale allow negative values. Sizes and flex
factors must be nonnegative. Each number must be finite. A length may also
interpolate a number followed by a fixed `px` or `%` unit. For example,
`width=pct(progress)` can use a function that returns `` `${round(progress)}%` ``.
The page checks the number before applying the unit.

Use `translate` with one or two pixel lengths and `scale` with a number. Grid rows
and columns accept up to 16 tracks in `px` or `fr`. Write the units in the
template and interpolate only the numbers.

The page publishes its initial lengths in markup. In an accepted turn the
shared style writer assigns the `style` attribute once per node with at least
one changed bound declaration. Every other node and every turn without a
changed declaration receives zero style assignments. Refused and dropped turns
write zero. A frame, scroll, resize or browser inset change evaluates zero
bound lengths and makes zero style assignments. On a turn that changes a
binding input the retained evaluator can visit each length that reads it.

## Repeating tiles

An SVG `pattern` repeats a single drawing. Bind `x` and `y` to the pan offset
and bind `width` and `height` to the tile spacing. With
`patternUnits="userSpaceOnUse"`, these lengths use the SVG’s coordinate system.
A ruler and its rows can share the same pattern by using the same `fill` URL.

```text
svg width="100%" height=48:
  defs:
    pattern id="ticks" x=origin width=spacing height=8 patternUnits="userSpaceOnUse":
      rect width=1 height=8 fill="#ffffff"
  rect width="100%" height=8 fill="url(#ticks)"
  rect y=16 width="100%" height=8 fill="url(#ticks)"
```

## Box shadows

The snapshot and live binding use the kernel's CSS writer for up to eight
shadows, including inset shadows. The first shadow paints on top. Each layer
accepts pixel offsets, nonnegative blur, signed spread and a fixed or
`light-dark` colour. Invalid lengths keep the runner's grammar refusal.

A constant shadow ships CSS and no script in release. A state-bound shadow
selects a transaction when its site is in the document's settled tree. A local
shadow toggle uses the transport-free transaction runtime, including in
literal build routes whose activated view and actions leave the router unread.
The development property map includes `box_shadow` when the plan uses it.

A mounted paired shadow, including a finite alternative of a mounted live
binding, enables `color-scheme` on the document or the fragment mount. The
automatic scheme declares `light dark`; the manifest's `userInterfaceStyle`
declares just `light` or `dark` from first paint, even on a plain page or a
page with a single palette. An authored subtree scheme takes precedence.
Fixed and empty shadows leave the page's scheme alone.

Development can apply edits to the fixed style table. A token edit that
changes a live shadow alternative requires a rebuild. Source and token edits
that change which documents declare a paired shadow scheme also require a
rebuild. The edit checks the emitted scheme and alternatives before returning
a style table.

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

## Awaited layout and style publication cases

| Case | Current behaviour |
| --- | --- |
| Adjacent images and outer SVGs in a plain block | Inline baseline alignment leaves the text descent below them. |
| A link with an href in a plain block | The browser supplies inline flow and an underline. |
| A horizontal rule | The browser supplies its margins and inset border. |
| A padded search field with an explicit width | Native search input keeps border-box sizing. |
| A development source style edit | The rebuild comparison finds the first `hostSites=` and `let hostStyles=` text in emitted scripts. An authored string containing either spelling is a case for passing the tables directly from emission. |
