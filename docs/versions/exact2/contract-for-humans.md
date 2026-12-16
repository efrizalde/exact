# Contract: a guide for humans

Contract describes an application's interface, state, and interactions. Exact
compiles it for the web and native hosts. You write the view once, in CSS's names
and layout; what you leave unsaid (controls, colour, type, how a press or a scroll
feels) is each platform's own (LLP 1115). Network access, persistent
storage, and substantial computation belong in a TypeScript or Rust data module.

This guide describes the implementation on `main` on 2026-10-02, including
immutable action locals, record construction, inferred action effects, and
component-level providers. The compiler and its tests are the authority.
Older Exact examples with `writes` clauses or component `contract` blocks no
longer compile.

Read this guide in order to learn the language, or use the contents as a reference.
The [agent guide](contract-for-agents.md) organizes the same language around
implementation and verification. The [grammar reference](contract-grammar.md)
collects syntax, operator precedence, built-in functions, tags, and events.

## Contents

1. [Run an app](#run-an-app)
2. [Your first component](#your-first-component)
3. [Files, indentation, and literals](#files-indentation-and-literals)
4. [Values and types](#values-and-types)
5. [State, derives, and actions](#state-derives-and-actions)
6. [Expressions and functions](#expressions-and-functions)
7. [Views and repeated content](#views-and-repeated-content)
8. [Components, providers, and slots](#components-providers-and-slots)
9. [Resources and mutations](#resources-and-mutations)
10. [Writing the data module](#writing-the-data-module)
11. [Styling and layout](#styling-and-layout)
12. [Input, events, and commands](#input-events-and-commands)
13. [Navigation and documents](#navigation-and-documents)
14. [Time, motion, and geometry](#time-motion-and-geometry)
15. [Graphics, media, and native extensions](#graphics-media-and-native-extensions)
16. [Platform facts and localization](#platform-facts-and-localization)
17. [Testing, diagnostics, and delivery](#testing-diagnostics-and-delivery)
18. [Where to go next](#where-to-go-next)

## Run an app

From an Exact checkout with its pinned Rust toolchain and Bun installed:

```sh
bun install --frozen-lockfile
bun host/web/dev.mjs --app caltrain
```

Open the URL printed by the server, edit `apps/caltrain/app.contract`, and save.
The web build normally uses the JavaScript target; games use wasm. The build
reports unsupported features rather than silently selecting a different result.
Native builds require their platform tools. See the root
[quick start](../README.md#quick-start) for toolchain installation.

To scaffold a separate application, run from the Exact checkout:

```sh
bun scripts/exact.mjs new ../hello
```

The new app has `app.contract` (its interface), `app.ts` (its data module),
`app.json` (its manifest) and `app.test.contract`; a native verb generates its host
crates under `.exact/`. It consumes this checkout by path; `EXACT=<path>` names another
checkout, and the app's verbs run with `EXACT` set to the checkout they use. Its generated
`exact.mjs` runs the web and native commands (`bun exact.mjs test`, for example; `bun exact.mjs
test web tests/*.test.contract` runs the files named, from the current directory,
in turn); run it with no verb to list them, and see the [tooling reference](reference.md).
Stopping or killing `bun exact.mjs web` stops its dev server too.

You can compile a standalone Contract file without running a host:

```sh
cargo run -q -p contract -- build /path/to/app.contract --json
```

Below, `contract` stands for `cargo run -q -p contract --`.

A successful compilation is `[]` and exit status 0. It checks the language and
produces a plan; it does not prove that a data source is implemented or that an
app's measured layout works. The app build also bakes its initial data and layout.

## Your first component

This is a complete file. Save it as `app.contract` and compile it with the command
above. To run it, put it in a scaffolded app in place of its `app.contract`, delete
the scaffold's `greeting` entry from `sources` in `app.ts`, and replace
`app.test.contract` with the test under
[Testing](#testing-diagnostics-and-delivery).

```contract
component Counter
  state count = 0
  action increment
    count = count + 1
  action reset
    count = 0
  view
    column gap=12
      text `Count: ${count}` role="heading" aria-level=1 testId="count"
      row gap=8
        button press=increment testId="increment"
          text "Add one"
        button press=reset testId="reset"
          text "Reset"
```

The first component is the app's root. `state` holds a value, and an `action`
changes it. `view` describes the visible tree. Indentation makes the two buttons
children of the row. `press=increment` binds an action; it does not call that
action while building the view. A template puts the current count into text.

`testId` gives the driver a stable name for a node. It is separate from `id`,
which host commands and geometry functions use.

## Files, indentation, and literals

Top-level declarations start in column 1. Use spaces for indentation; two spaces
per level is the formatter's style. Blank lines and `//` comments are ignored.
There are no semicolons or braces around declaration bodies.

The top-level forms are `component`, `shape`, `fn`, `style`, `decoration`, `atom`,
`keyframes`, `timeline`, `font`, `sound`, `theme`, `color-profile`, `routes`,
`members`, `use`, and `test`. A file can contain multiple declarations. Used files
may supply reusable declarations; the importing file's first component remains
its root.

```text
use Card, Badge as StatusBadge from "./parts.contract"
use Item, pulse from "./models.contract"
```

Each file has its own names (LLP 1091): its own declarations, and the names its
`use` lines list. Nothing comes along unnamed: if `parts.contract` uses `Icon`,
`Card` still works, but this file writes `Icon()` only after naming it too,
from `./icons.contract` or from `./parts.contract`, which passes on what it
names. The refusal names the lines a file lacks, and `contract fmt --uses
app.contract` writes them in every file of the app. `as` renames one name in
this file. Any component, shape, `fn`, style,
keyframes or timeline can be named; there is no `export` keyword.

Two files may declare the same name: each file's references mean its own
declaration. One name brought into a file twice from two files' declarations
(two however alike their text), or brought and also declared, is refused;
declare it once and `use` it from that file, or rename one with `as`. Fonts stay
app-wide, like CSS's `@font-face`.

A `use` names one of three things:

- a file of the app: `./parts.contract`, or `../lib/row.contract`, as long as
  it stays inside the app's directory (or, when the entry is a symlink whose
  real path lies outside it, inside either that directory or the directory the
  entry's real file is in);
- a built-in: `use Activity from "exact:motion"` is the one app-wide timeline
  for loading indicators, so every spinner keeps one rhythm;
- a package: `use Card from "@acme/ui"` reads an installed package's
  `.contract` files, found in `node_modules` as Node finds JavaScript. Its
  `package.json` `exports` maps `.` (and any subpaths) to `.contract` files;
  without `exports`, `index.contract`. A local library is a dependency too:
  `"@me/ui": "file:../ui"` in the app's `package.json`, or a Bun workspace.
  A build installs a `file:` package again (`bun install --frozen-lockfile`)
  when its directory no longer matches what `node_modules` holds, so an edit
  to it reaches the next build. A package's own relative uses stay inside the
  package.

A library can supply components, shapes, functions, styles, keyframes and
timelines. Its components may own resources and mutations using sources declared
by its own package's module, and may `send` through a send that module
declares once its file `use`s that send, with the app supplying
the required grants. They may
also own tasks at bounded uses, or take data through props, `inject` and slots.
Fonts it names are the app's to supply.
Contract never imports JavaScript or TypeScript. Import cycles and unknown names
are refused. Keep external work behind the data interface.

Identifiers start with an ASCII letter or underscore. Letters, digits, and
underscores can follow. A hyphen followed by a letter is part of the identifier:
`background-color` is one name. Consequently, `a-b` is a name; write `a - b` for
subtraction. `x-1` is still subtraction, but spaces make the intention clearer.

| Literal | Examples |
| --- | --- |
| Number | `0`, `12`, `0.5`, `-8` |
| String | `"Hello"`, `"line\nbreak"` |
| Template | `` `Hello, ${name}` `` |
| Boolean | `true`, `false` |
| Empty option | `none` |
| Present option | `some(value)` |
| Empty list | `[]`, with its element type determined by context |

Use ordinary decimal numbers, double-quoted strings, and backtick templates.
Exponent notation is a number (`1e3` is 1000). Single-quoted strings, digit
separators, `null`, and `undefined` are not the language's literal forms.
Strings and template text accept the escapes `\n`, `\t`, `\"`, `\\`, ``\` `` and `\$`, and a Unicode code
point as JavaScript writes it, `\u{2011}` or `\u2011`. Templates can contain
expressions, quoted strings, and nested templates. Keep an individual string or template on one
source line.

Newlines inside parentheses, brackets, and expression braces continue the same
logical line. Element attributes may continue on deeper-indented lines:

```text
text title
  role="heading"
  aria-level=2
  color="-exact-secondary-label"
```

An attribute continuation starts with `name=`. A child starts with a tag or a
component use. Use `contract fmt --stdout file.contract` to preview canonical
formatting, or `contract fmt file.contract` to write it.

## Values and types

Contract has closed types: `number`, `string`, `bool`, declared records,
`option<T>`, and `T[]`. Component interfaces can also use the bare type
`action`. There is no authored `any`, nullable field shorthand, or arbitrary
JavaScript object. The compiler infers states and derives, and a state may
declare its type (`state picked: option<Item> = none`); fields, component props,
injections, and function signatures declare theirs. A list type is written as in
TypeScript: `string[]`, `Item[]`, `option<number>[]`.

```contract
shape Fields
  title: string
  pinned: bool

component Editor
  state fields = Fields(title="Untitled", pinned=false)
  action rename(value: string)
    fields = Fields(fields, title=value)
  action pin
    fields = Fields(fields, pinned=not fields.pinned)
  view
    column gap=8
      input value=fields.title input=rename testId="title"
      button press=pin testId="pin"
        text (fields.pinned ? "Unpin" : "Pin")
```

`Fields(title=…, pinned=…)` constructs a record and must supply every field
exactly once. `Fields(fields, title=value)` copies the base and replaces named
fields. It does not mutate the base. Fields are read with `fields.title`.
Only app-declared shapes can be constructed this way; compiler-owned shapes
such as `Router` and `Geometry` come from their designated operations.

Records, lists, and options are values; equality is structural. Shape definitions
must be finite and nonrecursive. Required record fields are never defaulted by
record construction. A resource's placeholder is a separate concept.

An `option<T>` is either `none` or `some(value)`. Unwrap it explicitly:

```text
derive selected = first(items)
derive caption = match selected {
  case some(item) => item.title,
  case none => "Choose an item"
}
```

The `some` branch's binding exists only in that branch. Both arms are required.
A state initialized to `none` needs enough information elsewhere, usually an
action's assignment of `some(...)`, to infer the element type, or a declared
type (`state picked: option<Item> = none`). Actions, derives and the view all see
that type. Similarly, `[]` needs an inferable list element type. A list
literal such as `[1, 2]` holds its items, which share one type; a list the screen
keeps for the session (a selection, open ids) is built in Contract, and a list the
app keeps across launches comes from the data module.

## State, derives, and actions

A `state` is stored. A `derive` is a computed expression over its dependencies.
Prefer a derive when a value can be calculated from existing data; there is no
reason to keep a second mutable copy of a filtered list or a display label.

```text
state query = ""
derive visible = items.filter(item => item.title.includes(query))
action search(value: string)
  query = value
```

Components may own states, derives and actions. A root or a child at a bounded
use may also own resources, mutations and tasks, each for its instance's lifetime.
Data-sized list rows receive shared data and actions through props. State initializers read props,
injects and earlier states only: they run before any resource answers or
derive is computed. Derives can be declared in dependency order
or another order, but their dependency graph must be acyclic.

An action's state reads observe the state at its start. Its writes land together.
This is different from a sequence of imperative assignments in JavaScript:

```contract
component Snapshot
  state count = 0
  state observed = 0
  action step
    count = count + 1
    let before = count
    observed = before
  view
    button press=step testId="step"
      text `${count}/${observed}` testId="value"
```

After the first press, the text is `1/0`. The local `before` saw the old count,
and the compiler warns of the read (`analyze-read-after-assign`). To reuse a newly
computed value, compute it once first:

```text
action step
  let next = count + 1
  count = next
  observed = next
```

`let` is immutable, belongs to its block, and is visible to following statements
and nested blocks. It cannot shadow an existing visible name, be reassigned, or
be read before its declaration. Separate branches may each declare their own
local of the same name. Locals do not become application state.

Actions support assignments to their own states and mutations, `let`, `send`,
`refresh`, host commands, calls of actions, `if`/`else`, and option `match`
blocks. They have no loops, `return`, or `await`. An action calls another action
of its component, an `action` prop or an injected action as a statement:
`arrive(path)` runs `arrive`'s statements right there, in the same commit, and
they too read the state the action started with. So a helper does not see what
its caller assigned before the call; the compiler warns of such a read
(`analyze-read-after-assign`) and asks for the value to be passed
(`arrive(next)`). A name that is a host command, such as `focus`, stays the command, and calling an action, prop or inject that
shares a host command's name is refused: rename it. A call returns nothing: share calculations through
`fn`. The compiler infers the state an action writes, through its calls. Do not
write a `writes` clause.

## Expressions and functions

Arithmetic, comparisons, boolean logic, field reads, and conditional expressions
work where values are expected. Conditions must be booleans: a nonempty string,
nonzero number, list, or option is not implicitly true.

```text
count > 0 and not loading
selected != none
items.length > 0
busy ? "Working…" : "Save"
```

`and`, `or`, and `not` also accept `&&`, `||`, and `!`. Logical operators and
conditional branches short-circuit. Use parentheses around a composite node
attribute or positional expression to make its boundary obvious.

A file-scope function is one typed expression:

```contract
fn plural(n: number): string = n == 1 ? "item" : "items"

component CountLabel
  view
    text `3 ${plural(3)}`
```

Functions have no effects, cannot recursively call themselves or form cycles, and
do not capture component state (they can read `performanceNow()`). Pass values as
parameters. A `fn` with a standard function's name shadows it in free calls
(`round(1.5)` calls the app's `fn round`). See the grammar reference for the complete
[standard-function list](contract-grammar.md#standard-functions-and-intrinsics).

The web's string and array methods are written as methods, with their web names
and meanings: `title.trim()`, `title.includes(query)`, `items.length`,
`items.at(-1)`, `price.toFixed(2)`. The rest of the standard functions are called
as functions: `first(items)`, `round(n)`, `formatNumber(n, "compact")`. Writing
`trim(title)` is refused with the method form to write instead, and a method
Contract lacks (`items.reduce(…)`) is refused. `first` and `at` return options;
`at` counts a negative index from the end. There is no `items[0]` syntax.

`map` and `filter` accept a callback with zero, one, or two parameters: the item
and its zero-based index. The callback is a single expression, reads its lexical
environment, and returns a value. `filter` requires a boolean. `join` accepts a
list of strings, numbers, or booleans and a string separator.

```text
derive names = people.map((person, i) => `${i + 1}. ${person.name}`)
derive adults = people.filter(person => person.age >= 18)
derive caption = names.join(", ")
```

Callbacks can build records. They cannot return view nodes. Use `for` to build
repeated UI, not `map`. `sortBy(people, person => person.name)` orders a list by one
key, stably. General closures, reducers, comparator sorts, and arbitrary list
mutation belong in the data module when the supplied operations do not suffice.

## Views and repeated content

An element has a tag, an optional positional value, named attributes, and
indented children. A component use has a capitalized name and named arguments
inside parentheses. The compiler checks tags, attributes, leaf-node children,
and handler signatures.

```text
text "Heading" role="heading"
image "/assets/photo.jpg" width=120 height=80 object-fit="cover"
Card(title="Heading", selected=selected)
```

Positional values depend on the tag. Prefer a corpus example when using a new
tag. The app's root view must be exactly one element: an `if`, `for`, or `match`
there is refused, so put a stable element around conditional or repeated content.
A child component used inside an element may return a region or several nodes.

`if` conditionally creates nodes:

```text
column
  if pending(results)
    text "Loading…"
  else
    text `${results.length} results`
```

`match` renders an option's alternatives:

```text
match selected
  case some(item)
    text item.title
  case none
    text "Nothing selected"
```

`for` repeats a subtree, with an optional index and a required stable key:

```text
for item, i in items key=item.id
  row gap=8
    text `${i + 1}`
    ItemRow(item=item, open=open)
```

Keys identify rows across inserts, removals, and reordering. Use a unique durable
item identifier, not an index that changes when the list is edited. A child
component's state inside a row belongs to that row's key. Keep durable data in
the data module or retained app state; a removed row is not a persistent store.

For long lists, use a bounded virtualized collection:

```text
list virtualized=true height=500 estimated-item-height=64
  for item in items key=item.id
    column padding=12
      text item.title
```

The children of a `list` whose rows go down the page are its rows, and each
platform draws a row as its own list does: UIKit's separators and the cell's
highlight on iOS, a table on the Mac, one line between rows on the web and the
Linux desktop, none on Android. Draw no separator and no press of your own.
What you do write on a row wins: a border on its top or bottom edge replaces the
separator there (`border-bottom="none"` for a child that is no row, a count or an
empty state), and `appearance="none"` on the list keeps rows that are yours, a
transcript or a feed of cards. A list laid out sideways is a carousel and gets
none of it.

A virtualized list has one direct keyed `for`, whose body has one flow root.
A vertical list with `appearance="none"` can hold fixed content before and after
it. Put a second `for` inside an element (all its rows mount); fixed content
cannot hold a virtualized list. Fixed roots require nonnegative margin lengths, including percentages and
font-relative units, and static or relative positioning without vertical offsets
(`lower-collection-fixed-flow`).
Fixed children keep their authored sibling layout and stay mounted, including
when the `for` is empty. They have no data-row key or cell styling; give one an
`id` to reach it with element `scrollIntoView(id)`. The list's end, including
`scroll-start="end"`, `scrollFollowEnd` and `reachend`, includes the trail.
An eager `for` inside a fixed element still receives the development long-list
notice at 200 rows.
A vertical list needs a real height bound (`height`, `max-height`, or growing
`flex` in a bounded parent). A horizontal one needs a literal `display="flex"` and
a positive `height` in points, literal or computed, takes `estimated-item-width`
(literal or computed) and CSS's `gap` between its cards, and refuses
`justify-content` other than `flex-start`. Padding along the list's
axis is room before the first child and after the last, as in CSS: a length or an
`env()` inset, not a percentage. On iOS a list's pull-to-refresh spinner draws
below its `padding-top`, so a header laid over that padding does not hide it. A
virtualized list's `scroll-padding` insets where `scrollIntoView` aligns a row,
as in CSS: `scroll-padding-top` the height of that header brings a row to just
below it, and the first row to the very top. On iOS the row also lands clear of
the bars UIKit draws the list under (a header, or a composer it lifts into a
bar), as `scrollToItem(at:at:animated:)` does: `block="end"` puts the newest
message just above the composer. Any other scroll container takes it too.
Virtualized lists nest one level deep (an inner vertical list needs a literal
`height` or `max-height`); deeper nesting, masonry, wrapping, reversed lists, and
RTL horizontal collections are not supported.
`reachstart`, `reachend`, and `refresh` bind actions, optionally with captured
arguments, for fetching data. An estimate is a layout hint, not a data limit.

## Components, providers, and slots

A component declares its public inputs under `props`. Every declared prop must be
supplied exactly once, with a compatible type; props have no defaults. An action prop passes behavior
without giving a child access to its parent's state.

```contract
component App
  state chosen = ""
  action choose(value: string)
    chosen = value
  view
    column gap=8
      Choice(title="One", select=choose)
      text chosen testId="chosen"

component Choice
  props
    title: string
    select: action
  view
    button press=select(title) testId="choice"
      text title
```

For values needed throughout a component tree, use a component `provide` section
and a descendant's typed `inject` section:

```contract
component App
  provide
    accent = "-exact-system-indigo"
  view
    Label(title="Hello")

component Label
  props
    title: string
  inject
    accent: string
  view
    text title color=accent
```

A bare provider entry, such as `accent`, provides the existing value of that
name. A provider covers the component's entire view. The nearest providing
component wins. An unsatisfied injection is a compile error. `provide name =
value` inside a view is obsolete; use the component section shown above.

A slot allows a component to wrap caller-authored children:

```contract
component App
  view
    Card()
      text "Inside the card"

component Card
  slot
  view
    column padding=16 border-radius=12 background-color="-exact-secondary-background"
      children
```

Declare `slot` on the receiving component and place `children` in its view.
The supplied children retain their caller's lexical scope and providers rather
than the receiving component's `provide` section. This is one slot, not named
slots or an arbitrary render-function API.

A `slot` section may also list indented `name = expr` or bare `name` entries,
evaluated in the receiving component's own scope, to satisfy matching `inject`
fields of components inside that use's fill at any depth:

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

Slot entries reach only that use's fill, never the receiving component's own
view, so sibling uses hold independent state. An action listed under `slot` is
typed from the receiving component alone, so any parameter not inferred there
must declare its type. Shadowing an enclosing `provide` section or another
component's `slot` is a compile error, while nesting the same component reads
the nearer use.

## Resources and mutations

A resource is a reactive request to an app data source. The name reads as a value
of the declared type. When its inputs change, the runtime requests an answer
again. The source itself is implemented in TypeScript or Rust.

A mutation represents an explicitly requested operation. Its name reads as an
`option<T>`: `none` before an answer, `some(answer)` after one. `send` issues it;
ordinary assignment to `none` clears it and forgets an in-flight reply.

This complete Contract compiles; running it requires `loadItems` and `saveItem`
implementations in the app's data module:

```contract
shape Item
  id: string
  title: string
shape SaveResult
  ok: bool
  message: string

component Items
  state query = ""
  state notice = ""
  resource items = loadItems(query) as shape Item[]
  mutation saved as shape SaveResult refreshes items then afterSave
  action search(value: string)
    query = value
  action save(id: string)
    send saved = saveItem(id)
  action afterSave
    match saved
      case some(result)
        notice = result.message
      case none
        notice = ""
  action retry
    refresh items
  view
    column gap=8 padding=16
      input value=query input=search testId="query"
      if pending(items)
        text "Loading…"
      if failed(items)
        button press=retry testId="retry"
          text "Try again"
      for item in items key=item.id
        button press=save(item.id) testId=`item-${item.id}`
          text item.title
      text notice testId="notice"
```

The `refreshes items` clause asks `items` again when the reply lands. To show the
save before then, the data module exports an `overlay` for `loadItems` (the [agent
guide](contract-for-agents.md#optimistic-writes-the-overlay) has the pattern).
`then afterSave` runs an action in its own commit at the host's next clock
advance. The agent driver runs it at the end of the input that settled the
answer. The action may take one parameter of the mutation's answer type. It
receives the last reply admitted before it runs, even if the slot has changed.
A parameterless action reads the slot. A failure without an answer runs no
`then`. The action cannot send its own mutation.

`pending(resourceOrMutation)` asks whether a request is in flight.
`failed(resourceOrMutation)` asks whether its latest admitted request failed
without an answer. Both take the declared name. A failed mutation keeps its
previous value and runs no `then`; its next send clears the failure. A domain
error returned in a shaped answer is data, not a failed request.

`failure(resourceOrMutation)` says why: `none` until a request fails, then
`some` of a `Failure` record. Its `code` preserves a nonempty source `reason`,
such as a Snapback refusal's `SLOT_FULL`; otherwise it is an infrastructure
class (`offline`, `timeout`, `refused`, `shape`, `storage`, `error`; the grammar
says when each applies). `message` is for a developer; `reason` also retains
the source's domain code, or is empty.
The code and the reason are the same on every host; the message is not, so
branch on the code or the reason:

```contract
shape Item
  id: string

component Items
  resource items = loadItems() as shape Item[] else empty()
  derive banner = match failure(items) { case some(f) => f.code == "offline" ? "You're offline" : "Couldn't load items", case none => "" }
  view
    text banner testId="banner"
```

A data module reports `offline`, `timeout`, `refused` or `storage` only by letting
the `fetch` or storage rejection reach the runner; an error it throws of its own
without a nonempty `reason`, such as a plain error for an HTTP status or invalid
response, is `error`. A read source should
answer with a new value only when it has validated one. It should let a failed
refresh fail the resource so Exact can retain the prior answer and expose the
failure separately. A validated empty collection is a successful answer and may
replace the old collection. A source may return a shaped domain outcome when that
outcome is part of the read's meaning; it should not encode an unavailable read
as a successful empty value just to carry an error message.

Requests use newest-request-wins behavior: stale answers do not overwrite newer
requests. This determines which answer the runner adopts. It does not guarantee
that source work stops or undo storage operations already started. A failed
resource keeps its retained value or placeholder and clears pending. While a
replacement is pending, the view may still see the previous value, even after
the request's arguments change.

A private-data view should show a retained value only when its owner and
authorization match the current screen. An authenticated source must await the
app's shared current-session helper and verify that the session authorizes the
principal named by the request. The helper and auth generation are app code, not
Exact APIs. The app must advance its auth generation and clear its authorized
principal whenever the principal changes or signs out. A request tied to that
auth attempt should take the generation as a resource argument and return the
principal and generation as fields in its answer. The view should show private
data only when both fields match the currently authorized principal and
generation. Checking only the owner cannot distinguish signing into A, then B,
then A again. A pending session resource, or one that is merely not pending, does
not prove authorization. Put a non-secret account or tenant identifier in the
resource call; `signedIn: true` does not identify an account.

Before committing a refreshed session or shared owner-sensitive cache write,
recheck the auth generation when the write commits, including inside queued
work. When possible, store each owner's data under a separate cache key so a
valid result for account A can still populate A's cache while the user views
account B. If writes share a slot, guard the commit by owner and auth generation.
Do not discard a valid per-owner result only because another owner's request
became current. A changed input or explicit refresh allows another attempt.

A write log wants every send, not the newest. Declare the mutation `queue`
(`mutation saved as shape SaveResult queue then afterSave`): one request is in
flight, and each later send waits, in order, with the arguments it was made
with, until the reply before it has landed and its `then` has run. The source
sees one request at a time, `then` runs once per reply, and `pending(saved)`
stays true while anything waits. Assigning `saved = none` forgets nothing under
`queue`: every reply still lands. Keep newest-wins for a sign-in or a draft whose
late reply should be dropped (LLP 1092).

Independent writes a person may repeat before the first answers, such as two
renames or two comments, want every send at once. Declare the mutation
`parallel` (`mutation renamed as shape Renamed parallel refreshes issues`):
each send is asked when it is made, its write shows through the overlay until
its own reply and the answer asked after it, and its reply lands whatever else
is out. The slot and `failure(renamed)` follow the latest send that has
concluded, so a late reply never overwrites a newer outcome, and an earlier
send's failure shows unless a later send has already concluded. `pending`
stays true while any send is out, an assignment forgets no request, at most 64
sends are in flight, and there is no `then`. The source is called once per
send: one that reads local storage, changes it and writes it back must order
its own work, or the mutation should be `queue` (LLP 1161.000).

For a newest-wins mutation, the action that sends `saved` must not also
assign `saved = none`. Assignments commit after sends, so that reset can discard
the new reply even when it appears first. Hide a previous error while
`pending(saved)` instead. `none` means the slot contains no reply, not a failed write; use
`failure(saved)` for request failure and match the reply for a domain refusal.

A source sometimes needs changing context when deciding whether to refresh an
answer for the same logical entity. For example, a stored car status may need
the current minute to decide whether it must be fetched again:

```text
resource status = status(car) with minute as shape Status
```

The source receives `car`, then `minute`; changes to either ask again. `with`
accepts one or more expressions before `as shape`, and the call may be empty.
Call arguments identify the answer and should include its account or tenant.
Inputs after `with` are request context: they reach the source and trigger a new
request, but do not change persisted-answer identity. On hosts that persist
eligible store-reading answers, a returning launch can show the kept answer for
the same call arguments while the source is unready, even when a `with` input
changed. During a live replacement request, the prior displayed value may remain
visible even when call arguments changed, so private-data views must gate it by
owner and authorization. Neither call arguments nor `with` make a resource wait
for an upstream request to succeed. The default web JS target keeps no persisted
resource answers (LLP 1027.005 D5). Kept-answer diagnostics name a differing
argument and the state or resource it reads, never an identifying value.
The minute must already contain the current sample for the first ask; a timer
can update it thereafter. Use `refresh` or `refreshes` for values whose only job
is forcing another ask. Await true asynchronous prerequisites, such as a valid
session, inside the data source before issuing the dependent request.

Before an answer, a resource holds its baked value, its declared placeholder, or
its type's zero (`0`, `""`, `false`, `none`, `[]`, or a record of zeros):

```text
resource profile = loadProfile(id) as shape Profile else empty(name="Loading…")
resource profile = loadProfile(id) as shape Profile else previewProfile()
```

These are alternative declarations. `empty` supplies the type's zero, with named
constant field overrides for a record. A source-call placeholder takes plain-value
arguments, not state: a pure one is answered once at build, while one that draws
entropy or reads a device fact is evaluated on the host. The view shows its type's
zero while the source loads or its worker takes the turn. The source must answer
in that turn. See
[placeholder examples](../contract/corpus/placeholder.contract);
[RealWorld](../apps/realworld/app.contract) uses `else empty(…)`.

The app build bakes initial resource values into its plan for first paint. At
build there is no network, storage, store write or native module; a source that
needs a request is left unbaked and asked at run time. A baked value is only
the first frame: every host asks the TypeScript module again at launch (a native
host once the module loads after first pixel), even for a source with no
arguments, so what the module knows at launch reaches the view. `logs` names
each resource that showed a build-time answer and what its ask answered. Generate
the interface rather than guessing it:

```sh
cargo run -q -p contract -- types path/to/app.contract -o /tmp/app.contract.d.ts
cargo run -q -p contract -- rust path/to/app.contract -o /tmp/shapes.rs
```

Generated declarations are build artifacts. The data module's
`export const grants` governs network and storage permissions; a source name alone
grants nothing. The next section writes one end to end;
[Fieldnotes](../apps/fieldnotes) is a larger storage example.

## Writing the data module

The view asks; `app.ts` answers. The README's todo list keeps its data in memory.
This app keeps a reading list in SQLite, so it survives a restart, and shows a
quote fetched from the network. It was made with `exact new`, and its test passes
on the web host, macOS and the iOS Simulator.

```contract
shape Book
  id: string
  title: string
shape Saved
  ok: bool
  message: string
shape Quote
  text: string

component ReadingList
  state draft = ""
  state notice = ""
  resource books = books() as shape Book[]
  resource quote = quote() as shape Quote else empty(text="…")
  mutation saved as shape Saved refreshes books then afterSave
  derive quoteError = match failure(quote) { case some(f) => f.code == "offline" ? "Check your connection to reload the quote." : "Couldn't reload the quote.", case none => "" }
  derive saveError = match failure(saved) { case some(_) => "Couldn't save this book. Try again.", case none => "" }
  action reloadQuote
    refresh quote
  action edit(value: string)
    draft = value
  action add
    if draft.trim() != "" and not pending(saved)
      notice = ""
      send saved = addBook(draft.trim())
  action afterSave
    match saved
      case some(result)
        notice = result.message
        if result.ok
          draft = ""
      case none
        notice = ""
  view
    column padding=24 gap=12
      text "Reading list" role="heading" aria-level=1
      text quote.text color="-exact-secondary-label" testId="quote"
      if quoteError != ""
        row gap=8
          text quoteError color="-exact-secondary-label" flex=1 testId="quote-error"
          button press=reloadQuote testId="retry-quote"
            text "Try again"
      row gap=8
        input value=draft input=edit submit=add placeholder="A book" aria-label="New book" disabled=pending(saved) testId="title" flex=1
        button press=add disabled=(draft.trim() == "" or pending(saved)) testId="add"
          text "Add"
      if saveError != ""
        text saveError color="-exact-system-red" testId="save-error"
      text notice testId="notice"
      for book in books key=book.id
        text book.title testId=`book-${book.id}`
```

Generate the types `app.ts` imports, and regenerate them whenever a source's
arguments or declared shape change:

```sh
bun exact.mjs contract types app.contract -o app.contract.d.ts
```

```ts
import type { Answer, Database, Result, Sources, Storage } from './app.contract.d.ts';

export const appId = 'com.example.reading-list';
// One capability per line: what this module may reach. Nothing else is allowed.
export const grants = [
  'sqlite.open app:/data/books.db',
  'net.fetch https://api.quotable.kurokeita.dev',
].join('\n');

// An open database locks its file, so a read and a write that overlap (a
// mutation and the refresh it triggers) would refuse each other as busy.
// One queue, one open at a time.
let queue: Promise<unknown> = Promise.resolve();
function withBooks<T>(storage: Storage, work: (db: Database) => Promise<T>): Promise<T> {
  const run = queue.then(async () => {
    const db = await storage.sqlite.open('app:/data/books.db');
    try {
      await db.execute('CREATE TABLE IF NOT EXISTS books (id INTEGER PRIMARY KEY, title TEXT NOT NULL)');
      return await work(db);
    } finally { await db.close(); }
  });
  queue = run.catch(() => {});
  return run;
}

const sources: Sources = {
  // A read: SQLite rows to the declared `Book[]`. Integers arrive as
  // bigint, so convert them. At build (bake) time there is no storage: the
  // refusal's code is 'bake', and an empty list is the first frame's value.
  // The app asks again when it runs.
  books: (_args, _store, storage): Promise<Result<'books'>> =>
    withBooks(storage, async (db) => {
      const { rows } = await db.query('SELECT id, title FROM books ORDER BY id');
      return rows.map(([id, title]) => ({ id: String(id), title: String(title) }));
    }).catch((error) => {
      if ((error as { code?: string }).code === 'bake') return [];
      throw error;
    }),
  // A write, sent by the `saved` mutation; `refreshes books` reads the list again.
  addBook: ([title], _store, storage): Promise<Result<'addBook'>> =>
    withBooks(storage, async (db) => {
      await db.execute('INSERT INTO books (title) VALUES (?)', [title]);
      return { ok: true, message: `Added ${title}.` };
    }),
  // A failed read must not replace the last quote with an empty one.
  quote: async (): Promise<Result<'quote'>> => {
    const response = await fetch('https://api.quotable.kurokeita.dev/api/quotes/random');
    if (!response.ok) throw new Error('The quote request failed.');
    const body: unknown = await response.json();
    if (body === null || typeof body !== 'object' || !('quote' in body) || body.quote === null || typeof body.quote !== 'object' || !('content' in body.quote) || typeof body.quote.content !== 'string') {
      throw new Error('The quote response is invalid.');
    }
    return { text: body.quote.content };
  },
};

export const answer: Answer = (source, args, store, storage, native) =>
  sources[source](args, store, storage, native);
```

Each name the Contract calls (`books()`, `addBook(…)`, `quote()`) is a key of
`sources`. A source receives its arguments as an array, then the store (secrets),
`storage` (files and SQLite), and the native module, if any. It returns the
declared shape, or a promise of it. A resource and a mutation are answered the
same way; the difference is only who asks and when.

**Grants.** `grants` lists, one per line, everything the module may reach. A
call outside them fails. The capabilities are:

| Grant | Allows |
|---|---|
| `net.fetch https://api.example.com` | `fetch` to that origin (`https://*.example.com` for its subdomains; `https:` or `http:` for every origin of the scheme, as a CSP scheme source, except a literal cloud metadata address such as `169.254.169.254`). Native checks each redirect before contact. Web checks the final response URL. On render-server pages, `connect-src` uses app grants: a hop outside the page origin and app grants is blocked before contact (`Network`); a hop the app grants but this source does not can receive a 307 POST body and return to a source-granted final URL, succeeding on web while native refuses. Static and dev pages have no such CSP, so even an app-ungranted hop can be contacted and a return chain can succeed. Without CSP, an ungranted final URL fails after contact, naming where it led: `outside the app's grants (net.fetch): redirected to https://other.example` |
| `net.websocket wss://api.example.com` | a WebSocket to that origin (`wss:` or `ws:` for every origin of the scheme) |
| `sqlite.open app:/data/name.db` | `storage.sqlite.open` on that path |
| `fs.read app:/data/dir`, `fs.write app:/data/dir` | `storage.fs` under that prefix (`app:/data`, `app:/cache`, `app:/tmp`) |
| `secret.keep name` | `store.keepKey(name, pair)` and `store.key(name)`: a P-256 key pair kept by the platform |
| `storage.kv scope`, `env.read NAME` | a host's key–value scope and environment variable (`grants/src/lib.rs`); a data module has no API for them yet: its `storage` is `fs` and `sqlite`, so keep key–value data in a file or a table |

**What catches people.**

- *A source cannot repeat a timer, and ambient clocks skip bake.* `setInterval`,
  `requestAnimationFrame` and `requestIdleCallback` are refused at build time
  and on every executor; use a Contract `task` to repeat work. `Date.now()`,
  `new Date()` without a value, `performance.now()` and `Math.random()` work
  against the host's deterministic clock and seeded substream (CSPRNG in
  production), alongside `crypto.getRandomValues` and `crypto.randomUUID`,
  but a resource that calls them is excluded from launch bake and SSR caching
  and logs `[ambient-clock]`. Pass `exactTime()` or `performanceNow()` from
  Contract when the value should bake, cache or stay reactive (the
  [data-module reference](reference.md#generate-typescript-data-source-types)
  has the full rules). An answer may wait with `setTimeout` or
  `AbortSignal.timeout`: the timer is due on the app's clock, the agent's
  `clock +N` fires it, and it is cleared when its answer gives its value.
- *There is no storage or network at build time.* The build bakes each
  resource's first value into the plan, and a storage or `native.call` then is refused
  with `code: 'bake'`. An uncaught refusal leaves the resource unbaked;
  its placeholder (or the type's zero) shows until the app asks again at launch.
  Catching that code can also supply a first-frame value, as `books` does.
  Other source errors still fail the build. A source used as an `else` placeholder
  must answer at bake without storage. A `fetch` also stays unbaked; an `else`
  placeholder supplies something better than the type's zero, as `quote` does.
- *An open database locks its file.* A mutation and the refresh it triggers
  overlap, and the second `open` fails as busy. Queue every open, as
  `withBooks` does.
- *A save need not be awaited.* An editor answers from memory and saves in
  the answer, unawaited; the answer is there at once and the write finishes
  behind it, in the order the edits were made, on every host:

  ```ts
  edit(store, args) {
    song = apply(song, args);
    storage.fs.atomicWriteFile(PATH, new TextEncoder().encode(JSON.stringify(song))).catch(note);  // started now, not awaited
    return song;
  }
  ```

  Call storage in the answer rather than chaining it on a promise, keep a
  failure (`note`) to say in the next answer, and put writes that must stay
  together in one `transaction`.
- *SQLite integers are `bigint`.* Convert them (`String(id)`, `Number(n)`)
  before returning; a Contract `number` is not a `bigint`.
- *A domain refusal from a write is data.* A write source may return `ok: false`
  with a message so the view can explain the refusal. A thrown error produces
  no new mutation reply: the mutation keeps its previous value and runs no
  `then`. A failed read should fail its resource so Exact retains its last valid
  answer.
- *`app.ts` imports local files and pure-JavaScript packages.* The bake bundles
  a package's code (ESM or CommonJS, its `browser` build first), as Excord's
  `fflate` is. One that needs Node (`fs`, `Buffer`), the DOM or a native addon
  is refused by name. An `import type` (or a name used only as a type) may
  reach any package's declarations, such as the rows `snapback4 types` writes
  to `snapback/generated/api.ts`, and every build checks against them.

**Testing with storage.** Each authored test gets an empty store of its own,
apart from the app's real data. An ad hoc `agent` drive has none unless it
names a scratch store with `--storage`:

```contract-test
test "a book is added and kept"
  clock settle
  type "title" "Middlemarch"
  tap "add"
  clock settle
  expect text "notice" == "Added Middlemarch."
  expect text "book-1" == "Middlemarch"
```

```sh
bun exact.mjs test web                    # each test starts with an empty store
bun exact.mjs agent web --storage demo "type title Dune" "tap add" "clock settle" tree
```

A native scratch store is kept between drives (`--reset-storage` empties it), so a
second `agent ios --storage demo` opens the list the first one saved. On the web the
store is Chrome's profile for that name, served at one origin, and starts empty
each drive: the second drive passes `--keep-storage` to open the saved list
(Firefox and WebKit drives always start fresh). A test's `reload` restarts the app on its store within one drive,
including a data module's `secret.keep`.

**Rust instead.** A data module can be a Rust crate rather than `app.ts`:
`bun exact.mjs contract rust app.contract -o shapes.rs` generates the shapes as
structs with their conversions, and [Caltrain's data crate](../apps/caltrain/data/src/lib.rs)
answers its sources that way. The [Exact developer reference](reference.md#generate-typescript-data-source-types)
covers placement on a worker, live replacement, and the platform limits.

## Styling and layout

Use CSS names and values: `font-size`, `background-color`, `object-fit`,
`text-overflow`, and `line-clamp`. There are no React Native aliases such as
`fontSize`, `resizeMode`, or `numberOfLines`. A style attribute is `name=value`,
not a JavaScript style object.

A bare box uses CSS defaults, including `display: block`, `box-sizing:
content-box`, `flex-direction: row`, and `flex-shrink: 1`. `row` and `column`
are convenience flex containers. Do not infer flex behavior from arbitrary
parenthood, and do not assume border-box sizing. Set it when it matters.

Numeric dimensions normally mean pixels. Unit-bearing values and keywords are
strings: `width="50%"`, `height="auto"`, `padding-top="env(safe-area-inset-top)"`,
`width="calc(100% - 24px)"`, and CSS's `min()`, `max()` and `clamp()` over px,
percentages, the safe-area insets and viewport lengths: `padding-bottom="clamp(15px,
env(safe-area-inset-bottom), 60px)"`, `bottom="calc(max(15px,
env(safe-area-inset-bottom)) + 44px)"`, `width="min(50%, 600px)"`. `env()` is the
document's safe area; `var(--exact-safe-area-inset-top)` (and `-right`, `-bottom`,
`-left`, `-start`, `-end`) is the part of the safe area that reaches the box on a native
host (LLP 1123 D9). A route and any child whose border-box edge stays clear of the band
read 0 there.
`-exact-safe-area-ignore="container bottom"` lets the route or an edge box extend into the
bottom band and read its depth (D3, D4). On Apple hosts
`var(--exact-owner-safe-area-inset-<side>, <fallback>)` reads the owner view's current raw
`safeAreaInsets` from inside the route. Other hosts use the fallback (D17). On native hosts
a margin that reads its own box's inset moves the edge it reads (`lower-value-moves-reader`).
A browser resolves the inset by CSS inheritance. See the [safe-area recipe](recipes/safe-areas.md).
The compiler and kernel check supported values for each property. `line-height=1.5` is a ratio
and `line-height="24px"` is fixed.

A reusable `style` contains literal style values:

```contract
style Panel
  padding=16 gap=8 border-radius=12
  background-color="-exact-secondary-background"

component App
  view
    column class=Panel padding=24
      text "A padded panel"
```

The element's own attributes override its class. `class=(c1 ? Active : c2 ?
Pending : none)` chooses among named styles (or `none`, up to 16 arms; constant
conditions fold statically). This is not CSS selector matching, a
cascade, or a string of multiple class names. Put computed values on the node;
style bodies are constant. Style rows omitted by the selected style revert to
their defaults rather than keeping another style's previous value. A style
can also hold the props `backgroundMaterial`, `glassGroup` and `buttonStyle`.
In a conditional class, each prop must be set in all arms or none, unless
the element supplies its own value. Use `backgroundMaterial="none"` to remove
a material.

Useful property families include flex/block layout; sizes and min/max sizes;
padding, margin, and gaps; borders and radii; overflow and clipping; text metrics
and wrapping; color and gradients; transforms, shadows, filters, and animation;
and SVG presentation properties. The actual declaration inventory is
[`kernel/tables/schema.json`](../kernel/tables/schema.json), with authored names
and shorthands resolved by [`tags.rs`](../contract/lower/src/tags.rs). Use those
instead of assuming every CSS property or unit exists. A value is held to one
grammar on every host, a computed one too: `background-image` takes
`linear-`, `radial-`, `conic-` and `repeating-linear-gradient()` with percentage
stops; linear/radial stops also take px lengths. A template naming `url(` fails the build, and a
computed value that is refused at run time is dropped and journaled on the web
as on a Mac (`invalid background-image value …; unset`), never painted by the
browser alone.

`backdrop-filter` accepts `none`, one `blur()` and/or one `saturate()` in the
order written. For example, `backdrop-filter="blur(12px) saturate(1.14)"`
blurs the backdrop, then increases its saturation. `saturate(0)` is grayscale;
`saturate(180%)` is the same as `saturate(1.8)`. A function may appear only once.
Web, macOS and the painted hosts (Android 12 and later, Windows and Linux)
apply these functions; iOS/tvOS use the fixed `.light`
system material approximation. macOS samples only the parent layer's subtree
and clips children to the filter's border box, so make a glass panel a sibling
of what it covers (a floating composer beside its scrolling transcript), not a
child of an empty wrapper. `backgroundMaterial` wins when
both are present, and backdrop filters do not animate.

Bound scroll containers. A typical full-height column gives its scroller
`flex=1 min-height=0`; an isolated scroller can use a numeric height. A scrolling
area as tall as all its children is not a usable scrollport. The bake checks
measured layout as well as the compiler's structural checks.

Use `aria-label`, roles, and other admitted ARIA attributes where content alone
does not name a control. Keep accessible labels separate from driver `testId`s.
A literal `role` must name a concrete ARIA role, or it is refused.
They mean on every host what they mean in a browser: `aria-hidden` takes a
subtree off the tree and out of its ancestors' names; `role="checkbox"`,
`"radio"` or `"switch"` with `aria-checked` is that control, `role="img"` with a
label an image; `aria-labelledby` (the ids of the elements whose text names this
one, as a radiogroup names itself by its visible heading) wins over `aria-label`;
`aria-describedby` (the ids of the elements whose text describes
this one) and `aria-description` are its description. `aria-invalid`,
`aria-required`, `aria-haspopup` and `aria-current` (a navigation link's
`"page"`, a wizard's `"step"`) take their ARIA words or a bool; UIKit has no
property for those four, so iOS exposes the first three not at all and a
pressable's (a button's, a link's) `aria-current` other than `false` as its
selected trait, as `aria-selected` is.
`aria-activedescendant` names the active option while a field keeps focus
([combobox recipe](recipes/combobox.md)); the web exposes it, and other hosts carry it
without using it.
A data table is HTML's `table`: an
optional `caption`, then `thead`, `tbody` and `tfoot` row groups of `tr`s (or
`tr`s alone, which are a `tbody` of their own, as HTML's parser makes them),
each `tr` holding `th` header cells (`scope="col"` or `"row"`) and `td`
cells, any cell with `colspan` and `rowspan` (`rowspan=0` reaches the end of
its row group). Rows and cells may come from a `for`. A sortable
column's `th` takes `aria-sort` (`"ascending"`, `"descending"`, `"none"` or
`"other"`). The web and macOS expose the sort direction to assistive technology.
On the Mac, unstyled rows with one row of text headers and unspanned cells
give the table AppKit column headers. Put `press` on a `th` to sort the rows in your
app and set `aria-sort` to show their order. People can drag a divider to
resize a column. Its contents wrap at that width, which a named window
restores when reopened. Use `appearance="none"` on the table to keep the
authored presentation.

Terms and their descriptions are a `dl` of `dt` terms each followed by its `dd`
descriptions. The browser lays out the HTML elements. On native hosts the kernel
lays a table out as a grid. Its columns size to their content until resized.
Where columns share width (a span wider than the columns it covers, a table
narrower than its content), the grid shares it equally and the browser in
proportion to the columns' widths, so unequal columns can differ by a few
points (LLP 1153 D7.3). macOS, Linux and Windows expose a table's, a row's
and a cell's roles, and a description list's; iOS announces a table as a
data table and a `dl` as a list, its rows and cells with no role of their
own. A drawn range —
`role="progressbar"`, `"slider"`, `"meter"`, `"scrollbar"` or `"spinbutton"` —
takes `aria-valuenow`, `aria-valuemin` and `aria-valuemax` (numbers; ARIA's 0
and 100 where a bound is unsaid, and none for a `spinbutton`) and
`aria-valuetext`: it is one element, its children unread, and its value is the
platform's (UIKit's `accessibilityValue` as a percentage, "30%", a
`spinbutton`'s as its number, "3", or the text; AppKit's value, minimum and
maximum, the text its description). A `slider` or `spinbutton` is adjusted
by its own keys: give it `tabindex=0` and a `key` handler for the arrows.
A screen reader's increment and decrement (VoiceOver's swipe up and down,
TalkBack's and Windows' adjust) are then a keydown and a keyup at it, as
Safari sends them to an ARIA slider: ArrowUp and ArrowDown for a spin
button or an `aria-orientation="vertical"` slider, else ArrowRight and
ArrowLeft, swapped where the slider's `direction` is `rtl` (the
document's, unless the slider says its own). A `progress` or
`input type="range"` says its own value.
Leave font sizes, colours and control metrics unsaid and the platform supplies them;
what you set on a node wins.

Declare bundled fonts at file scope:

```text
font "Brand" = "assets/brand.ttf"
font "Body"
  400 = "assets/body-regular.ttf"
  700 = "assets/body-bold.ttf"
  400 italic = "assets/body-italic.ttf"
font "Flex"
  100 1000 = "assets/RobotoFlex.ttf"
```

These are syntax examples requiring real font files. Apply with
`font-family="Brand"`. Respect the font's license and use the app's asset layout.
A file is TTF, OTF or WOFF2, and its name ends in the format it holds
(`.ttf` or `.otf`, or `.woff2`). The web loads a WOFF2 file as a browser does,
and the native hosts decode it to the font it compresses. The build refuses a
file that is not one font a browser would draw: a font collection, which holds
several, bytes that are not a font or do not decode, and a font without one of
the tables a browser requires (`cmap`, `head`, `hhea`, `hmtx`, `maxp`, `name`,
`OS/2`, `post`, and its glyphs). A native binary built before WOFF2 faces
would draw a WOFF2 family in a fallback face, so the first WOFF2 face a native
app's `app.contract` declares moves its compatibility id and ships in a new
binary, not as an update. A face only its watch entry declares leaves the id as
it is, and the web's id does not move.
On the web JS target, each declared face is `font-display: optional`: a font
that arrives after its short block period is not drawn in that page view.
`app.json`'s `host.web.fontDisplay` (`swap`, `fallback`, `block` or `auto`)
replaces it. `swap` and `block` show the font when it arrives, and `fallback`
shows it only if it arrives within its short swap period (CSS Fonts 4 §2.4).
A face is an `@font-face` rule: one weight, or for a variable file a range
(`100 1000`), which draws every `font-weight` in it on the file's `wght` axis.
The one-line form takes the file's own ranges, so a variable file declared
with it covers all its weights. A file's `wdth` axis is its `font-stretch`
range: `font-stretch="75%"` (or `condensed`) draws narrower type on it, and
on `system-ui` San Francisco's widths on Apple. Any other axis is set by tag,
as CSS sets it: `font-variation-settings="'GRAD' 150, 'wdth' 60"`. A tag
it names wins over `font-weight` and `font-stretch` for that axis; prefer those
two where they say it. Text fields and Canvas 2D's `font` take the width too.
A file's `opsz` axis follows the font size; `font-optical-sizing="none"` keeps
the face's own.

`font-variant-ligatures` turns the face's ligatures on or off, as CSS does:
`none` keeps a ligating font such as Fira Code from joining `://` or `->` in an
address or code, and the other keywords (`no-contextual`,
`discretionary-ligatures`, …) name one kind each. Text fields take it too,
including Android's native fields. A terminal draws no ligatures; UIKit's
grouped list cells and content regions keep the font's own; widgets and the
watch refuse it.

Any other OpenType feature of the face is set by tag, as CSS sets it:
`font-feature-settings="'cv05', 'cv11', 'zero'"` draws Inter's tailed `l`,
single-storey `a` and slashed zero. A tag alone or `on` is 1, `off` is 0, and a
larger number, up to 65535, picks an alternate (`'salt' 2`); a tag the face
lacks does nothing. It is an element's property, not a `font` declaration's,
and it is inherited: it applies to the text under the node it is on, in
whatever face that text is drawn. Set it on the root to cover the app, or on
the elements that use the face when another face under the same ancestor has a
feature of the same tag (`cv05` is a different letter in each face). Up to
sixteen features are named in one value.
It applies after `font-variant-numeric` and `font-variant-ligatures` and wins
for a feature it names, so `'tnum' 0` undoes `tabular-nums`; prefer those
properties where they say it. It reaches text and text fields, including
Android's native fields, where `font-variant-ligatures` does.

## Input, events, and commands

Bind a controlled text field's current value and its editing action:

```text
input value=query input=search placeholder="Search" aria-label="Search"
textarea value=body input=editBody
```

An `input` handler should update raw draft state on every edit so live search,
validation and button enablement follow typing. A text field fires `change` on
Enter or blur; its handler should normalize the draft. A textarea commits when
editing ends. Use `submit` for explicit submission.

A text field is the platform's own by default (LLP 1104): `input` with no type
or `text`, `email`, `password`, `search`, `tel`, `url`, `number`, and `textarea`
outside the Markdown editor. On the web it inherits the page's font and
colour, as a CSS reset does. Disabled and placeholder appearances are the
platform's; CSS's `::placeholder` block, under the field or in a `style`,
colours its placeholder (`color` alone, its alpha its own). A background, border or radius makes it your own box, as in a
browser; `appearance="none"` says so explicitly. A row on any conditional
class or value arm counts. `appearance="auto"` asks for the native field and
refuses those rows; `background-clip` and `background-attachment` are allowed.
Appearance is a literal, from the class then your own attribute; use `if`
with two fields to switch it.

`input` and `change` carry the control's new value as the final action argument:
a string for a text field, textarea or `select`, a boolean for a checkbox or
switch, the radio's `value` for `type="radio"`, a number for `type="range"`, and
a `Picked[]` for a file input. An action taking one more parameter also
hears the target as the event leaves it, an `InputEvent`: its `value` (a
checkbox's own), `checked`, and a text field's `selectionStart`, `selectionEnd`
and `selectionDirection` ([form controls](contract-grammar.md#form-controls-radio-inputevent-setselectionrange)).
`hover` carries a boolean, and on the web only a mouse or a pen fires it, not a finger's touch;
`key` (keydown) and `keyup` carry a key name, and to an action that
takes one more parameter its `KeyboardEvent` (the modifiers, the physical key `code`,
whether it is an auto-`repeat`, and `isComposing`, whether an input method was composing). Captured arguments precede
the payload: `input=edit(item.id)` calls the bound action with the id followed
by the new text. This syntax is binding, not immediate evaluation.

Use explicit types when they make the interface clear; omitted action parameter
types can be inferred from event sites. There is no inline `() => …` handler;
a `key` action claims its key with the host command `preventDefault()`, and
keeps it from its ancestors' `key` handlers with `stopPropagation()`
([keys](contract-grammar.md#keys)).

The complete event inventory and payload groups are in the
[event reference](contract-grammar.md#events). HTML controls include `select` and
`option`, and `progress`: with `value` and `max` the platform's progress bar,
with no `value` its activity indicator ([progress](contract-grammar.md#progress-progress)); inspect [the control tests](../contract/cli/tests/it/controls.rs) for
the checkbox/switch, radio, range, select and date/time conventions instead of
assuming a browser Event object. `input type="radio"` is HTML's: the radios of
one `name` are a group, exclusive, and the arrow keys move the check among them.

An action can issue host commands such as `focus("editor")`,
`blur("editor")`, `copyText(text)`, and `openURL(url)`. Use an element's `id` for
commands that address a node. The [command inventory](contract-grammar.md#host-commands)
and linked checks describe the more specialized picker, sharing, formatting,
scrolling, and delivery commands. Commands are distinct from pure functions:
`openURL` does not return a Contract value, and a `fn` cannot issue it; to hear
whether the URL opened, name an element, `openURL(url, "opened")`, whose `change`
hears `opened` or `failed`. On the web, pass `target="_self"` (`openURL(url,
target="_self")`) to redirect the current tab to an `http` or `https` URL with
`location.assign` (preserving Back); native hosts ignore `target`. The compiler does not check most commands'
arguments, and hosts differ: headless Linux does not carry
`openURL`. Check the host you target.

A file `input` with no `accept`, an empty `accept`, or `accept="*/*"` offers any
file. A specific `accept` must be literal; types other than images and video
must be listed in `app.json`'s `file_handlers`. `showPicker` delivers a `Picked[]`
to the addressed element's `change` handler, while `showOpenFilePicker`,
`showDirectoryPicker` and `showSaveFilePicker` deliver `doc:` handle strings;
cancellation uses `cancel`. Where a browser has no open pickers (Firefox,
Safari) they refuse with `cancel` too: read `exactPage().canOpenFiles` to tell
that from a person's dismissal and offer an import instead. A save there still
works: what the app writes to its handle downloads under the suggested name. File content, durable storage, and permissions belong
in the data module. See [file-picker syntax](../contract/corpus/file-pickers.contract).

On tvOS, `focusGuide="auto"` on a container guides a remote move entering its
box to the descendant that last held focus, or its first focusable descendant.
Moving within the container keeps UIKit's geometry. Other hosts ignore the
attribute and retain their normal focus order.

### Choosing a native button

A `button` is the platform's own control by default. Giving it a background,
border or radius, rich children, or rows the native control cannot support
makes it your bare box. A class counts too, even when a row or incompatible
child appears on only one conditional arm. Write `appearance="none"` to ask
for your box explicitly, or `appearance="auto"` to require a native button and
get an error for unsupported rows or children. For example:

```contract
component NativeButtonExample
  state presses = 0
  action send
    presses = presses + 1
  view
    column gap=12
      button buttonStyle="filled" press=send testId="send"
        text "Send"
      text `${presses}` testId="presses"
```

Its first `text` is the title, its second is the subtitle, and one
`image "symbol:…"` is the symbol. These are semantic fields; the platform lays
them out. An image before/after the texts goes leading/trailing with
`flex-direction="row"`, or top/bottom with `flex-direction="column"`. A
symbol-only face needs a nonempty `aria-label`. macOS reports stand-ins where
`NSButton` cannot express gap, subtitle or wrapping.

`font-size`, `font-weight`, `color`, `white-space`, `line-clamp` and `text-align`
can be on the button or its texts; a text's own row wins. Apple uses the
platform's typography unless a row is written there (a class counts); the web
inherits the page's font and colour. Tab/menu projections keep the existing
ancestor `text-transform` on their projected title. `white-space="nowrap"` is one truncated
line; `line-clamp=2` caps wrapping; `text-align="start"` places the face at the
start of the box. An image can set its own `-exact-tint-color`, `font-size` and
`font-weight`; otherwise its symbol follows the title. One exception: where iOS
draws `buttonStyle="glass"` as glass (iOS 26's design), UIKit keeps the symbol in
the glass's own ink whatever the title's `color`, and the image's own
`-exact-tint-color` colours it. Image `width`, `height` and `object-fit` are
refused.

`gap`, or the gap for the chosen axis (`column-gap` in a row, `row-gap` in a
column), sets image-to-title spacing. Leave it absent for the platform's
spacing. Title-to-subtitle spacing stays the platform's. `align-items` and
`justify-content` accept only `center`. `-exact-control-size` takes `mini`,
`small`, `medium`, `large`; `-exact-corner-style` takes `dynamic`, `small`,
`medium`, `large`, `capsule`. `-exact-corner-style` is for native buttons only;
`-exact-control-size` also works on native `select` and single-line `input`
controls (directly or in a `control` part alongside `accent-color`) across
macOS (`NSControl.controlSize`), iOS and tvOS (`UIButton.Configuration.buttonSize`
on `select`; `UITextField` stays at Dynamic Type `.body` as a declared stand-in),
the web, and painted hosts (Linux, Windows and Android), and on segmented
controls (a `tablist` or `radiogroup`). `textarea`, `appearance="none"`
controls, `input type="file"` on Apple hosts, `input type="color"` on native
hosts, and terminal and watchOS targets refuse it.
With explicit `appearance="auto"`, `border-radius` sets a radius and wins over
the named corner style. Under the default, a radius makes the button bare. `padding`
and its longhands set content insets; leave them absent for the style's own.

`pointer-events="none"` passes touches through; `auto` restores them. Disabled
buttons keep authored colours; bind `opacity` when you want dimming. Native
buttons can use `commandfor` with `command="show-modal"`, `"show-popover"` or
`"toggle-popover"`, and `popovertarget`, including bound or empty targets (empty
means no target). `href`, `action` and swipe attributes stay refused.
`-exact-enabled` transitions are not available. Handlers are `press`, `focus`,
`blur`, `key`, `keyup` and `hover`.

The kernel's optional host measure hook supplies the fitting size before the
first frame and handles wrapping at the offered width. Existing hosts keep
their intrinsic-size report until they implement it.

`buttonStyle` needs a native button. With none, a button is the platform's
default: plain tinted text on iOS, as UIKit's and SwiftUI's own button is, a push
button on macOS, and bordered on the web, where a bare text button reads as
unstyled. So say what the action is: `filled` for the screen's main action,
`bordered` for one that must read as a button, and nothing for a
secondary or inline one (`contract vocab button`). If the default
makes your button bare, `lower-button-style` names the first reason: remove it,
or write `appearance="none"` without `buttonStyle`. The accepted styles are `plain`, `gray`,
`tinted`, `filled`, `borderless`, `bordered`, `bordered-tinted`,
`bordered-prominent`, `glass`, `prominent-glass`, `clear-glass`, and
`prominent-clear-glass`. This is a declared host-policy property, not a CSS
standard property. It can live in a style and can choose among checked literal
names. `appearance`, however, must resolve to a literal after class application;
use a view branch if switching between native and custom buttons.

Native buttons refuse backgrounds, borders, shadows, filters, `font-family`,
other typography or inner layout and `-exact-press-scale`. A refusal names a
custom `button` (without `appearance="auto"`) as the alternative. Size, place,
opacity and transforms remain admitted. `accent-color` tints the styles that support it
(`gray`, `bordered`, `glass` and `clear-glass` ignore it). Follow
[the native-button fixture](../scripts/fixtures/native-buttons.contract) and
[its compiler checks](../contract/lower/src/controls.rs) for the admitted forms.

A settings screen is a grouped list: a `list` whose `appearance` is the literal
`auto`. Its children are `section`s. A section's first child may be a `header`
and its last a `footer`, each holding a `text`; everything between is its rows.
A `header` may instead hold boxes of your own, such as a `row` of an `image`
and a `text` (an avatar beside a name). That header is custom: it keeps its
views in the platform's header, which still pins in a plain list, and its texts
name it for a screen reader. Several bare texts are refused; lay them out in a
`row` or a `column`. A `footer` holds one `text` only.
A row is read by its shape: an optional leading `image "symbol:…"`, a `text`
title, an optional second `text` (a value) or a `column` of two texts (a
subtitle), and an optional trailing accessory — a `forward-chevron` or
`checkmark` image, a checkbox or switch `input`, or a `button` holding only
`image "symbol:info"`. `destructive` draws a row red. Any other row is custom
and keeps its own views. A row with an authored `height`, `background-color` or
corner radius also keeps its views, including a row laid out as a column. A
subtitle column does too when it writes any of those or `min-height`. Authored
`align-items` or `justify-content` on either a nested column or a row laid out
as a column keeps its views too. Classes count as authored. Such nested
columns omit subtitle block padding when lowering can establish that their
row or column writes a box. Literal values and ternary arms are recognized;
a `none` arm keeps the platform padding. Other expressions keep that padding
because they may evaluate to `none`. Write explicit padding to control it.
The title-to-subtitle gap stays the platform's
unless you write your own gap. A row's own `min-height` alone still works
on a standard cell. A section written `background-color="transparent"` has no card: its rows sit on the list's background with no separators or corners, as a profile header does (LLP 1084 §6.2). That literal, written as is, is the only `background-color` a section takes, and such a
section takes no `class`. Another colour is refused because the system draws the card, and a
computed value is refused even when it comes to `"transparent"`, because whether a section
has a card is fixed when the app is built. A section that gains and loses its card is two
sections under `if`.

On a plain horizontal `row` with no class, control, accessory, or other layout properties,
literal `justify-content` (such as `"center"`) lays out its text and images in a full-width
inner row, which appears in `tree` as an anonymous view. Write `color` on the row to set
its inherited ink. A symbol in that box uses its authored font and inherits that ink unless
it writes `color` or `-exact-symbol-rendering` (with `-exact-symbol-palette`
for `palette`). A value text keeps the secondary label
colour unless it writes its own. On iOS a title and value speak as one cell while the title
has text. With an empty title, a named image stays available to VoiceOver unless it sets
`aria-hidden=true`. A standard cell tints its leading symbol unless the image writes `color`.
For controls, accessories, or conditional alignment, write an inner `row width="100%"` with
its own `justify-content`.

```text
list appearance="auto" listStyle="inset-grouped" flex=1
  section
    header
      text "Account"
    button press=openProfile
      image "symbol:person"
      text "Profile"
      image "symbol:forward-chevron"
    footer
      text "Who can see you."
```

A section's `box-shadow`, written directly or in its `class`, belongs to the
card around its rows, with the platform's corners. It excludes the header and
footer. State overrides and the shadow’s transition follow the card. On iOS
the rows remain UIKit list cells. A section without its card
(`background-color="transparent"`) takes no shadow. Keyframe shadow animation
on a grouped section is not supported yet and fails the build; use a shadow
`transition` instead. On iPad, pointer hover over a grouped section does not
activate its `:hover` shadow yet.

Row buttons and their detail accessories stay bare by default, preserving the
cell's title and action. Explicit `appearance="auto"` makes one a custom native control.

`listStyle` is `inset-grouped` (the default), `grouped`, `plain` or `sidebar`,
a literal. iOS draws UIKit's own list (`UICollectionView` with a list
configuration); the other hosts draw a sheet measured from it, and your own
attributes replace any of its rows. `sidebar` is UIKit's sidebar list at every
width, for a list of places to go (folders, sections); the hosts with no
sidebar list draw it as the plain list. A section's own `margin-top` or
`margin-bottom` is the space iOS leaves there too, collapsed with its
neighbour's as on the web (LLP 1084 §6.4).
The rest of a section's layout is the platform's, its rows one under another
across the card: besides those margins a section takes only `display` `"block"`
or `"none"` of its own layout, written or from its `class`, and the compiler
refuses any other (`lower-grouped-list`); lay rows out yourself in a `column`.
A row is as wide as its card, `border-box`, with the cell's insets as its
padding, so `width="100%"` keeps it in the card. The separator under it is the
platform's, in the platform's colour: `border-bottom-color` alone does not
recolour it; a bottom border you write (or `border-bottom-style="none"`) takes
its place under that row (LLP 1084 D7), except on iOS under a row UIKit draws as
a standard cell, which keeps UIKit's line and draws no border of yours.
See [the grouped-list fixture](../scripts/fixtures/grouped-list.contract)
and LLP 1084.

## Navigation and documents

A root-file `routes` table declares paths and an implicit router state. Nested
rows declare parentage; the path strings remain absolute patterns.

```contract
routes nav
  tab home "/"
    item "/item/:id"
  notfound

component App
  derive current = top(nav)
  action showItem
    nav = push(nav, path("item", "42"))
  action back
    nav = back(nav)
  action followLink(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${current.id}` navigationBack="back" navigate=followLink width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 gap=8
          header
            if e.name == "item"
              button id="back" press=back testId=`back-${e.id}`
                text "Back"
            text e.name role="heading" aria-level=1 testId=`route-${e.id}`
          if e.name == "item"
            text e.params.id
          button press=showItem testId=`open-${e.id}`
            text "Open item"
```

A navigation stack is built this way: one row per entry of `stack(nav)`, keyed by
the entry's id, so a retained screen keeps its state. The root's `navigationKey`
names the top entry, and each row's `navigationKey` names its own; the host
presents the stack from them. `navigationBack` names the `id` of the back control.
Each row is a direct child of the root and fills it: a covered entry is hidden, not
removed, so one in the flow would still take its room. Tabs with a stack each are
laid out as [the tabs corpus](../contract/corpus/tabs.contract) shows.
`navigate=` receives locations the host navigates to itself, such as link clicks
and browser history.

A row with `navigationPresentation="modal"` is a sheet on iOS; `navigationDetent`
sets its resting heights, space-separated: `large` (the default), `medium`, a
point height (`"300"`), a percentage of the sheet's tallest (`"45%"`, above 0%
and at most 100%; `"100%"` is `large`), or `fit-content`, the route's content
height, which follows the content as rows arrive or text wraps. A point height, a
percentage and `fit-content` stop at the sheet's tallest and leave out the bottom
safe area, which UIKit adds below; so under `viewport-fit="cover"` a route that
pads `env(safe-area-inset-bottom)` gets it twice. With one height the sheet does not
expand and shows no grabber; with several (`"300 large"`) it is dragged between
them, the first to start. UIKit takes them shortest to tallest, and a point height
and a share of the tallest cross on some screen (`"300 45%"` is 300 then 360 on an
800-point sheet, 300 then 270 on a 600-point one), so the heights before `large`
are of one kind, points or percentages (`medium` is half), each taller than the
one before, and `large` goes last; a literal that breaks this is refused. A point
height that a small screen's tallest reaches, with a taller detent after it, is
left out there, so `"900 large"` on a phone is `large` alone.
`fit-content` goes alone, as `"fit-content large"`, or last after ascending stops
below `large` (e.g. `"medium fit-content"`) as a content-height ceiling: stops at
or above the sheet's natural content height are omitted, so short content opens
fitted and taller content opens at the preceding stop and expands to fit its
content up to the available height.
It measures the route laid out on its own with its height left to its
content, as CSS's `fit-content` does, so nothing the sheet gives it counts:
rows do not shrink into it, and a percentage `height` or `flex-grow` takes
nothing from it. On iOS every viewport unit (`vw`, `vh`, `vmin`, `vmax` and their
`s`/`l`/`d` kin) is the window's in every sheet (`vmin` and `vmax` its
smaller and larger side), as CSS's `vh` is the viewport's and never a
dialog's, so `height: 50vh` is half the screen at any sheet height
and `min-height: 100vh` opens the sheet at its tallest. A scrolling route is
measured the same way; its rows can keep the default `flex-shrink: 1`. On a window
narrower than 840 pixels the web's sheet opens at the height iOS opens it at, its foot on
the window's, and stays there: it has no grabber and is not dragged between
heights. A route pushed inside it stays in it at that height, as in UIKit's
sheet. It is the tallest sheet in a window under 480 pixels tall (UIKit's compact
height), and on a touch screen while a text field in it has the focus, as UIKit
raises a sheet over the keyboard. A wider window shows the card it always does.
Android shows a modal route as Material's bottom sheet at these heights (`large`
the window below the status bar, `medium` half that; `fit-content` rests at
`medium`), dragged between them or down to dismiss, over a scrim
(`host/android/README.md`). macOS and desktop Linux ignore the detent
(LLP 1075.003 §9.11, LLP 1115.000 D4.8).

A sheet's sizing is its route's `navigationSizing`. `automatic`, the
default, is the platform's own sheet, as UIKit and SwiftUI present one: a form
sheet, centred at a standard size, on iPadOS 18 and later, and a page sheet
before. `page` is a page sheet, the window's full width, for a sheet whose
content needs the room, as a camera's or an editor's does; `form` is a form
sheet on every version; `fitted` sizes the sheet's height to its content across
iOS, Android, desktop and narrow web windows and refuses explicit
`navigationDetent` stops. On an iPhone and a closed iPhone Duo `automatic`,
`page` and `form` are the same full-width sheet. It is read as the sheet is
presented.

A route pushed while a sheet is on top is shown inside that sheet, which keeps the
detents of the route that opened it, and Back returns to the route before it in
the sheet. iOS and macOS show it in the sheet's own navigation stack, the web and
Android lay it out in the sheet's box, and desktop Linux in the box the sheet's
own route was laid out in. On iOS and Android a drag down, or a tap behind a sheet
with `closedby="any"`, closes the sheet with what was pushed inside it. A route
pushed over a `fullscreen` route is a page of its own.

`path("item", value)` checks the route and encodes its parameters. Always build
locations with it: a template literal as a location is refused and a string
literal is checked against the table, but any other computed string is not
checked. Parameter values can be strings or numbers. Declared route parameter
fields are strings; absent fields for another route are the empty string.

`push`, `open`, `replace`, `go`, `select`, and `back` return a router value; assign
the result to `nav`. `select` selects a tab by name. `top`, `stack`, and `depth`
read the router; `params(nav, name)` lists one parameter across the stack, and
`searchParam(entry, name)` reads an entry's query. Pushing the same URL already on
top does not add a duplicate visit. On the web, `go` outside a Back or Forward
traversal adds a visit even for a URL already beneath on the stack so browser history
records every link followed, while Back and Forward return to each entry's visit and
`back` still pops; native hosts keep `go`'s pop. The [router corpus](../contract/corpus/routes.contract)
shows a full retained navigation stack and tab UI.

A `head` element declares document metadata: `title`, `description`, `canonical`,
`image`, `robots`, `themeColor`, and `status` (a literal 404, 410 or 503). The innermost
active declaration wins field by field. `themeColor` sets the browser's toolbar colour
on the web. It takes a colour, `light-dark(…)`, `var(…)` or an `-exact-*` role. While it
is active, it replaces the manifest's `theme_color` tags, which return when it is no
longer active. Without it and without a manifest `theme_color`, the toolbar colour
follows the root background. The title updates the browser tab, the macOS
window and the iOS scene. On Windows, it sets the window caption and the
window's UI Automation name. An empty title clears both, and removing the title
restores the app name. On Android, it sets the activity title. An empty title
clears it, and removing the title restores the activity label. AOSP's desktop
caption displays the application label.
[AOSP window decoration source](https://android.googlesource.com/platform/frameworks/base.git/+/f4e211cf82c8c3bffa3afd671e66c95eafdd28ad/libs/WindowManager/Shell/src/com/android/wm/shell/windowdecor/DesktopModeWindowDecoration.java#780)

Use `scroll document` for document scrolling and ordinary `scroll` for an inner
scrollport. Both need a bound. A route the window shows alone, or a split's
detail beside its list, also scrolls the
page with its own `scroll`, unmarked, where the route is its `header`, boxes
above the scroller and the scroller filling the rest; `document=false` keeps it
inner (LLP 1048.003 D4). Route rows can declare `render`, `activate`,
`paint` and `pages` policies for the site's build, rendering and client-side view.
Leave `activate` unsaid unless a page needs otherwise: a rendered page then
loads no script until the reader acts, when nothing on it needs the runtime sooner
(LLP 1048.007). Follow
[the document corpus](../contract/corpus/document.contract) and
[the document tests](../contract/cli/tests/it/document.rs) for accepted policy
values and serving behavior (LLP 1048.003). A compiled interface alone is not a deployed website.

## Time, motion, and geometry

A task schedules one action, with no arguments:

```contract
component Clock
  state ticks = 0
  action tick
    ticks = ticks + 1
  task ticker mount
    every(1000, tick)
  view
    text `${ticks}` testId="ticks"
```

`every(ms, action)` first fires one interval after its instance mounts, and
`after(ms, action)` fires once, `ms` after that mount. `every` and `mount` intervals are
whole-number literals of at least 1; a gated or keyed `after(expr, action)` may compute its
delay (a whole number from 1 to 4,294,967,295), read when the gate turns true or `key=`
changes (`key=` is how the delay is read again).
`every(frame, action)` runs once per presented frame without catching up missed
frames. Each task body contains one schedule. A child at a bounded use owns the
same forms for its instance's lifetime; each firing runs in that instance's frame.
A task is a schedule, not a lifecycle hook. A hidden instance stays alive, so use
`when active` to stop its task while hidden. Each active `every(frame, …)` runs
once per frame per instance.

A task can wait for state instead of starting at mount:

```contract
component Undo
  state toast = ""
  state toastUntil = 0
  action deleted
    toast = "Deleted"
    toastUntil = performanceNow() + 5000
  action hideToast
    toast = ""
  task hide when toast != "" key=toastUntil
    after(5000, hideToast)
  view
    text toast testId="toast"
```

The timer exists while `toast != ""` holds, as an `if` arm's nodes do, and a new
`toastUntil` restarts it, as a new key makes a new `for` row: a replaced toast
gets its whole five seconds. Nothing runs when the gate changes, and an idle task
keeps no host awake. The action runs at the deadline exactly, so it clears the
toast without testing the time again. Gates, keys and computed delays read state, never `performanceNow()`
(LLP 1092).

`performanceNow()` reads milliseconds since this launch of the app on the runner's clock (it
restarts at 0 on every launch; the driver's clock under the agent); it is not a date, and
anything stored or sent takes `time.epochAtZero + performanceNow()` instead. For the date, read the reserved `exactTime`
source and add `time.epochAtZero + performanceNow()`. There is no `now()`; the
compiler refuses it and names both. Advancing the clock alone does not
necessarily trigger rendering: a derive using `performanceNow()` reevaluates when a later
commit evaluates it. Use a task when the display must tick.

Use CSS `transition` for changes to supported properties and `keyframes` with
`animation` for authored motion:

```contract
keyframes breathe
  from opacity=0.4
  50% opacity=1
  to opacity=0.4

component Motion
  state open = false
  action toggle
    open = not open
  view
    column gap=12
      button press=toggle testId="toggle"
        text "Toggle"
      column opacity=(open ? 1 : 0.4) transition="opacity 200ms ease" height=40
      text "Working" animation="breathe 1.6s ease-in-out infinite"
```

Keyframe values are evaluated at compilation using the runtime's pure operations:
list literals, `.at()`, option `match`, templates and pure built-ins, including
`toFixed` and `formatDecimal`. Only executed branches are evaluated. Reading
state, resources, props, the clock, the locale or a host capability is refused
by name. Keyframes animate paint and transform properties, not layout ones
such as `width`. Styles remain literal-only. CSS easing and the admitted `-exact-spring(…)` timing function, which
belongs only inside `transition`, are not interchangeable guesses: copy the
appropriate [motion fixture](../contract/corpus/spring.contract).
In a `list virtualized=true` row, an animation waits until its row first
shows in the list (`-exact-animation-trigger="view"`, the default), because the list
builds rows before they scroll in; `-exact-animation-trigger="none"` starts it when
the row is built, so the row arrives settled. Revealing a row preserves an authored
`animation-play-state="paused"`. A row that stays mounted plays only once;
retiring and mounting it again starts a new play.

`-exact-exit-animation`, `-exact-layout-transition`, and presentation timelines
(`-exact-drag-timeline`, `animation-timeline`, `animation-range`, `timeline-scope`) are
declared extensions with bounded behavior, not arbitrary layout animation.

A value that follows a scroll is CSS's scroll-driven animation, not a `scroll` action
that writes state (one round trip behind the scroll). `scroll-timeline` on a scroller
names its offset; `view-timeline` on any node names that node crossing its nearest
scroller; `animation-timeline` names either, or is `scroll()` or `view()`, and
`animation-range` takes lengths, percentages and the view ranges (`cover`, `contain`,
`entry`, `exit`, `entry-crossing`, `exit-crossing`). Every host moves the consumer in the
scroll's own frame, and the web leaves it to the browser
([agents' guide](contract-for-agents.md#motion-that-follows-a-scroll)).

For direct manipulation, `pan`, `panrelease`, `heightrelease`,
`transformgeometry`/`transformrelease`, and `reorderdrop` supply measured payloads.
The transform pair must be declared together. The height, transform and reorder
drags start only from a handle that names its target's `id` with `heightDragFor`,
`transformDragFor` or `reorderFor`, and `reorderdrop` belongs to a vertical
`list virtualized=true` or a grouped settings list, whose reorder rows are keyed by strings. The platform owns gesture
recognition and competition with scrolling; Contract does not define a general
gesture arena. A `heightDragFor` handle names its unique strict ancestor by `id`.
The target needs `box-sizing="border-box"` and a finite nonnegative point height
(such as `height=200`). A percentage, `auto` or an omitted height cannot bind.
The handle and its ancestors must be displayed, enabled and non-inert.
The compiler warns with `lower-height-drag-ineligible` when it can prove a
requirement fails; computed values remain runtime checks.
See [Interaction Gallery](../apps/interaction-gallery/app.contract) and
[Spark](../apps/spark/app.contract) for complete bindings.

`frame("id")` reads the last laid-out border box where the viewer sees it, as
`getBoundingClientRect` does: in the viewport, every scroll offset above it
applied (the page's too), and every transform, its own and its ancestors'.
`measure("id")` asks for its height-auto layout, at the same origin, under its
current offer; its id is literal. Both are action-only and return `Geometry`,
including `unavailable` and `provisional`; handle those flags rather than assuming
layout already happened. Geometry reads are not reactive view expressions.

## Graphics, media, and native extensions

SVG uses SVG's tags and presentation names: `svg`, `g`, `path`, `rect`, gradients,
masks, filters, text, and the rest of the admitted vocabulary. SVG `text` is
context-sensitive. `foreignObject` works on the web, but draws nothing through SVG
`use`, and is refused on native hosts until a native box-in-scene implementation
exists.

Canvas has two distinct providers: an app data module can record Canvas 2D calls,
and an optional GPU module can provide a surface. Contract declares the canvas
and its arguments; it is not a drawing-command language. Heavy computation and
game loops belong in those modules. See [Canvas Gallery](../apps/canvas-gallery/app.contract),
[SVG Gallery](../apps/svg-gallery/app.contract), and [the game workspace](../game/README.md).

`image`, `video`, `audio`, `iframe`, and Markdown-capable text/editors use host facilities.
Use `object-fit` for replaced media; distinguish text content from markup.
[Video Player](../apps/video-player/app.contract) shows playback bindings and
[Markdown Stress](../apps/markdown-stress/app.contract) selection and editing;
[Markdown](../apps/markdown/app.contract) is a reader. A Markdown reader
(`text markup="markdown"`) renders on every host. The Markdown editor and
`format()` run on the web, macOS and iOS; on Linux, Windows and Android a
`textarea markup="markdown"` is a plain textarea of the source. Linux has no
`video`. Windows shows an `iframe` in WebView2, a window above the app's own
drawing: painted content that overlaps the frame is hidden behind it. Linux shows
an `iframe` in the system's WPE WebKit 2.54 or later and draws its picture as part
of the app's own paint, on every display and headless; where WPE WebKit is not
installed (Debian testing and unstable package it; Debian 13 has 2.48, and Ubuntu
and Fedora do not package it yet) the frame keeps its box and
draws nothing, the journal says why, and the frame's `error` fires with that
reason in place of `load`, so the app can show something else. A Windows frame
without the WebView2 runtime does the same.

A hyphenated tag can address the app's native module: the bake checks the tag
against `app.json`'s `modules` list, and its unknown attributes pass to the
module unchecked; a known attribute styles or labels the module's box, and one
the box has no use for is refused. A package view is declared in a dependency's
`exact.json` `views` and accepts only its declared props and events beyond standard
box attributes and common module events (`lower-native-attr` for an undeclared
attribute). Merely inventing a tag does not create a widget. Native
modules and GPU capabilities are separate optional artifacts; they do not add
features to every core build. Use [Photo Editor](../apps/photo-editor/app.contract)
as a concrete native-module example.

## Platform facts and localization

Host-owned facts arrive through five reserved sources: `exactViewport`,
`exactPage`, `exactDelivery`, `exactSurface`, and `exactTime` (the date, locale and
time zone). Declare the fields you read with their supported names and types;
the bake refuses a field the source does not have, though compilation alone does
not.

```contract
shape Viewport
  width: number
  height: number

component Responsive
  resource viewport = exactViewport() as shape Viewport
  view
    column
      if viewport.width >= 900
        text "Wide layout"
      else
        text "Compact layout"
```

`exactPage().platform` identifies the host from the first frame. Declare
`platform: string` or an enum over the following values in the page resource's shape.
The native hosts report
`ios`, `macos`, `tvos`, `watchos`, `android`, `linux` or `windows`.
A browser or server-rendered web page reports `web`, a terminal app reports
`terminal`, and a runner booted without a host reports `headless`. A browser
on an Android phone therefore reports `web`.

`exactPage` answers the page's facts by the web's names: `visibilityState`
(`"visible"` or `"hidden"`), `onLine`, `canShare`, `canOpenFiles`, `lang` (the
page's language: the resolved strings table when the app has tables, else
`app.json`'s `lang`, defaulting to `"en"`), `dir` (`"ltr"` or `"rtl"`, the page's
writing direction; `string` or `enum<"ltr", "rtl">`: the host's process direction
where fixed at launch, such as macOS, else the resolved strings table's script
direction, else `"ltr"`), and
`hasFocus`, which is `document.hasFocus()`: true while the app's window has the
system's focus, false while another app or window is in front. An app that
tells the person something can show it in the window while it has focus and
post a notification otherwise.

```contract
shape Page
  hasFocus: bool

component Finished
  resource page = exactPage() as shape Page
  view
    main
      if page.hasFocus
        text "Build finished"
```

Prefer responsive branches driven by dimensions and actual capabilities to
inventing platform-specific Contract files. Safe-area lengths use CSS `env()`;
viewport metadata uses the root element's `viewport-fit` and `interactive-widget`
attributes. On the web JS target the two are literals: the page's HTML fixes the
viewport policy before the app runs, so the build refuses a computed value.
`exactViewport` also carries `prefersReducedMotion`,
`prefersReducedTransparency`, `prefersContrast` and `prefersColorScheme`: facts
for the app to honor, not automatic engine policy. `displayMode: string` reads
CSS's current `display-mode`: the browser's media query on the web (in Chrome,
an agent's `prefer display-mode` replaces the reading and leaves the query
alone). macOS, Windows and desktop Linux windows report `fullscreen` while the
window is in full screen. When not in full screen, a macOS or Windows window
reports `window-controls-overlay` while the overlay is enabled, and every
native host reports `standalone` otherwise. On
`exactPage`, `navigationType` is how the browser loaded the page
(`navigate`, `reload` or `back_forward`), and empty in a native app. Available fields are documented beside their source validation (LLP 1039); start with [the viewport corpus](../contract/corpus/viewport.contract).

Localized strings live in the app's `strings/<locale>.json` files. Author calls
such as `t("greeting", name=person.name)`, with `{name}` in the table value. The
key must be a literal; keys and placeholder names are checked at compilation. The
base table is `en` unless `app.json` sets `strings.base`, and a translation may
omit keys but not add them. The locale comes from the host; lookup falls back from
the exact tag to shorter tags, then to the base. An app's own language setting
calls `setLocale("de")` in its action, and `setLocale("")` for "System": the
choice stands over the host's locale, is kept across launches, and applies before
the next launch's first frame, so the setting needs no mount task.
`exactTime().resolvedLocale` (which is `""` when the app has no strings tables)
and `exactPage().lang` follow it; `exactPage().dir` follows the selected table's
script direction except where the host fixes its process direction at launch (as
macOS does); `locale` and `formatLocale` stay the device's. See
[the locale fixture](../host/web-js/conformance/locale) and
[the string tests](../contract/cli/tests/it/strings.rs).

`formatTime`, `formatDate`, `formatDay` and `formatNumber` are deterministic
formatting calls with specific accepted format literals. They format in the
locale of the strings table the app shows, as `Intl` formats it: with a `de` table
`formatDate(at, offset, "medium")` is `26.09.2026` and `formatNumber(1234.5,
"decimal")` is `1.234,5`, and `setLocale` moves them with the text. An app with no
tables, or only English ones, prints en-US. A table's region is its formats' region,
so an app that wants British dates ships `strings/en-GB.json` (it may be `{}`).
The viewer's forced 12- or 24-hour clock applies; dates are Gregorian in every
locale ([formatting by locale](contract-grammar.md#formatting-by-locale)). Their
vocabulary is not a general `Intl` options object. App-specific wording belongs in
app `fn`s.

## Testing, diagnostics, and delivery

Put authored interaction tests in `app.test.contract`, beside the app:

```contract-test
test "the counter increments"
  expect text "count" == "Count: 0"
  tap "increment"
  expect text "count" == "Count: 1"
  expect state count == 1
  tap "reset"
  expect state count == 0
```

These steps exercise the first example. Parse a test file with `contract test`;
run it against a built app with the driver:

```sh
cargo run -q -p contract -- test path/to/app.test.contract
bun scripts/agent.mjs web --test path/to/app.test.contract
```

Use the correct `--app`, `EXACT_APP_DIR`, and host build for your application;
without either, the driver uses Caltrain. The driver refuses stale artifacts and
prints the needed rebuild. `clock settle` advances animation deterministically
(it reports `settled: false` while a repeating timer or an infinite animation
runs, as in the Clock and Motion examples); `clock +1000` advances by a second.
Do not replace virtual time with sleeps.

For diagnosis, use `build --json`, `symbols --name <name>`, and
`build -o /tmp/app.plan --map`, which writes `/tmp/app.plan.map.json`. The
development source map connects node layout
to declarations, component calls, and style origins, and says each source's
SHA-256 as compiled (`sources`), so a reader can tell a file moved since. Then drive the actual app:

```sh
bun scripts/agent.mjs web tree state logs "screenshot /tmp/app.png"
```

Compilation, baking, and interaction are different checks. If a view is blank,
inspect `tree`, `layout`, resource state, and logs before changing random styles.
If a resource fails, check the source implementation, its generated types and
grants, and its bake behavior. If an event fails, check the captured arguments,
payload type, current action binding, and whether the node exists.

`app.json` also controls delivery policy. From the app, `bun exact.mjs deploy` is a
dry run, which expects a committed tree (or `--dirty`); publication uses `--yes`,
an origin, a signing key, and the configured signed streams. Before
changing trust or publishing, read [the reference](reference.md) on
`EXACT_UPDATE_TRUST` (LLP 1030.000). Writing Contract does not require inventing a deployment
service. `bun exact.mjs push` publishes a working-tree edit to installed release binaries
immediately; `--watch` repeats it on save. A save to any file under `assets/` or `deck/`
(whatever its type) or to a source file starts a push; a save under `.exact/`, `target/`,
`node_modules/` or `.git/` does not. `push` needs a production build receipt or
existing stream and the signing key. It has no dry run and publishes no web root.
To put an iOS app on someone's iPhone, run `bun exact.mjs share`: it
builds the app and prints an AppDrop link that installs it with their own Apple ID.
An app that takes updates on iPhone (`deploy.store.ios` is not `"0"`) needs a
verification key in `deploy.signing.keys`. Without one, `share` stops before it builds,
with code `update_keys_missing`. Add `"deploy": { "store": { "ios": "0" } }` to
`app.json` for a build that takes no updates, or name a key.
With `EXACT_EXPERIMENTAL=1`, `share` builds on Exact Build when this machine cannot build
for iOS (no Xcode on a Mac, no Apple cross SDK on Linux, or another system), or on any
machine when `EXACT_BUILD=1` is also set. The first such share stops with code `exact_build_login`
and names a page where you sign in to Expo; then run
`bun exact.mjs share --login <the number the page shows>`, which saves the token to
`~/.exact-build-token`. `EXACT_BUILD_URL` names another instance of the service, whose
token goes in a file of its own.
The AppDrop link's label is the app's version: `version` in `app.json`, else a non-empty
`EXACT_VERSION`, else `0.1.0`. A share that rebuilds nothing leaves the label as it is.

## Where to go next

| Need | Working source |
| --- | --- |
| Small stateful app and tests | [Caltrain](../apps/caltrain/app.contract) |
| Record updates and locals | [records](../contract/corpus/records.contract), [let](../contract/corpus/let.contract) |
| Providers and caller-owned slots | [provide](../contract/corpus/provide.contract), [slot](../contract/corpus/slot.contract) |
| Lists | [lists](../contract/corpus/lists.contract) |
| Date and time formatting | [Caltrain](../apps/caltrain/app.contract) |
| Requests, storage, editing | [Fieldnotes](../apps/fieldnotes/app.contract) |
| Authentication and redirects | [RealWorld](../apps/realworld/app.contract) |
| Navigation | [routes](../contract/corpus/routes.contract) |
| Motion and direct manipulation | [Interaction Gallery](../apps/interaction-gallery/app.contract) |
| Text flowing around shapes | [Text Flow](../apps/textflow/app.contract), [Reflow](../apps/reflow/app.contract) |
| All language forms | [grammar reference](contract-grammar.md) |

Read current source examples rather than predecessor design documents. A feature
in a predecessor's design document is historical evidence, not proof that the current compiler
accepts it. When the compiler refuses something, keep its diagnostic id and
source range: its suggested accepted form is often the quickest next step.
