<!--
`contract vocab` with no name prints the card (LLP 1116.010 D1): what a builder looks up one call at a
time, in one read, at most 12 KB (`contract/cli/tests/it/vocab.rs` holds it). `contract/reference/CARD.md` is the same
text checked in for builders that read files and for the docs site (LLP 1116.011 D1; a test keeps the two identical). `card.rs` generates it from
the tables: the functions from the roster and the grammar, the parts from `exact:content`'s calls, the
steps from docs/recipes/tests.md, the session's commands from contract/reference/operations.txt (each verb checked against cli/tables/operations.toml), the symbols from the
schema. This file holds what no table says, and a test checks it against them: every tag, attribute and
event named below exists, every function it rewrites exists, every `contract` block compiles.

A section is `## name`. `functions`: `name: text` replaces that function's generated line, `name: (text)`
adds words to it. `tags`: `tag tag | attribute attribute | event event`, checked word by word. `how`: a
`### title`, its rule, one fence: `contract` lines of an app without its frame (a test puts the file-level lines,
the component's and the view's in place and compiles it) or `contract-test` (parsed); the `--flags` a rule names
are checked against cli/tables/operations.toml.
-->

## intro
Look up: `contract vocab <name> …`; list: `--all`.

## functions
at: xs.at(i) -> T?  (-1 is last)
calendarDiff: calendarDiff(from, to, "years"|"months") -> number?  (whole; YYYY-MM-DD)
concat: xs.concat(ys) -> T[]
filter: xs.filter(x => bool) -> T[]
flat: xs.flat() -> T[]
first: first(xs) -> T?
formatDate: formatDate(msOrDayKey, offset, "medium"|"month-year"|"month-day"|"iso") -> string
formatDay: formatDay(then, now, offset, "day"|"day-time"|"list"|"section") -> string  (Today)
formatDecimal: (cents to "12.34"; literal digits)
formatNumber: formatNumber(n, "compact"|"decimal"|"percent"|"currency", "USD"|digits) -> string  (1,234.5; 26%)
formatTime: formatTime(ms, offset, "short"|"2-digit") -> string  ("2:13 PM"; offset: min east of UTC)
frame: (action)
includes: s.includes(x) -> bool  (text or list)
indexOf: s.indexOf(x) -> number  (-1 for none)
isEmpty: s.isEmpty() -> bool
join: xs.join(sep) -> string
length: s.length -> number  (text or list)
map: xs.map(x => U) -> U[]
measure: (action)
parseNumber: (none for "12px")
performanceNow: (ms since launch)
rangeFrame: (action)
reset: reset(r, url) -> Router
round: (half up)
slice: s.slice(start, end?) -> text|list
sortBy: sortBy(xs, x => key, "desc"?) -> T[]  (stable)
t: t("key", name=value) -> string  (localized)
toFixed: (literal digits)
toString: x.toString() -> string

## tags
view box row column main nav article aside section header footer hr table caption thead tbody tfoot tr th td dl dt dd | id testId role title tabindex | press hover keydown keyup focus blur contextmenu dblclick
text | markup | selectionchange
image | alt | load
button | disabled buttonStyle destructive | press
link | href | press
input | value type inputmode min max step maxlength placeholder enterkeyhint autocomplete autocapitalize autofocus disabled readonly checked name accept multiple | input change submit select selectionchange beforeinput
textarea | value placeholder maxlength enterkeyhint | input change select selectionchange beforeinput
select | value disabled | change
option | value
time | datetime format
progress | value max start end
list | listStyle virtualized refreshing scroll-start | reachstart reachend refresh
scroll | scrollTop navigationScroll keyboardDismissMode | scroll scrollend
dialog | closedby | cancel close

## rules
- Event payload follows captured args: text (field/`select`/date), bool (checkbox/switch), number (range), none (`press`/`submit`). `change=set(i.id)` calls `set(id, payload)`.
- For text fields, `input` and `change` handlers may take an `InputEvent` after the new text.

```contract
component App:
  state low = ""
  state on = false
  action edit(v: string, e: InputEvent):
    low = v
  action setOn(b: bool):
    on = b
  view:
    column:
      input(value=low, input=edit, inputmode="decimal", min=-40, aria-label="Low")
      input(type="checkbox", checked=on, change=setOn, aria-label="On")
```
- `select(value=v, change=set)` holds `option("Label", value="x")`. Tabs: `row(role="tablist")` + `button(role="tab", aria-controls="panel-x", aria-selected=…, press=…)`, panel `column(role="tabpanel", id="panel-x")`; `routes nav:`, `tab`, `select(nav, name)`.
- Numeric `min`/`max`/`step`. A negative `min` adds ± to `inputmode="decimal"`.
- Slate v1: `type T = { ... }`, `enum E = A | B`, `x with { f: v }`, `T?`, `x?.f`, `x ?? d`, `.find`/`.some`/`.every`, `&&`/`||`/`!`, `elif`, `tag#id`, view `let`, `style=[...]`, `api`, `data x: T from "./f"`, `pages=…`, `assert`, `preview`.
- Use `"symbol:<role>"`, or `symbol:sf/<name>` on Apple.
- Not in Contract (`vocab <name>`): abs pow sqrt sort reduce contains padStart parseInt.

## how
### a second screen, a sheet
Use routes. Sheets use `navigationPresentation="modal"`. Match Cancel to `navigationBack` (`pattern list-detail`).
```contract
routes nav:
  home "/":
    edit "/edit"
action open:
  nav = push(nav, "/edit")
action back:
  nav = back(nav)
action save:
  nav = back(nav)
main(navigationKey=`${top(nav).id}`, navigationBack="back"):
  for e in stack(nav) key=e.id:
    if e.name == "home":
      column(navigationKey=`${e.id}`, position="absolute", inset=0):
        header:
          text("Notes", role="heading", aria-level=1)
          button("New", press=open)
    if e.name == "edit":
      column(navigationKey=`${e.id}`, navigationPresentation="modal", position="absolute", inset=0):
        header:
          button#back(press=back, aria-label="Cancel"):
            image("symbol:close")
          text("New", role="heading")
          button(press=save, buttonStyle="bordered-prominent", aria-label="Save"):
            image("symbol:checkmark")
```
### a confirmation
Confirm via `aria-label`. Use `press` + `command="close"`, omit `press` for Cancel. Open via `command="show-modal"` or `showModal(id)`.
```contract
state n = 1
action remove:
  n = 0
button("Remove", commandfor="remove", command="show-modal")
dialog#remove(role="alertdialog", aria-label="Delete it?"):
  button("Delete", press=remove, destructive=true, commandfor="remove", command="close")
  button("Cancel", commandfor="remove", command="close")
```
### a timer
`every(ms, act)` repeats. `after(ms, act)` runs once. See `vocab timers` for `wait=frame|update|scrollend|idle`, `max`, `tolerance`.
```contract
state now = 0
task tick mount:
  every(1000, step)
action step:
  now = performanceNow()
text(`${now}`)
```
### keeping a value
Root `state` ≤16 KB (number/string/bool or option/list thereof). Store records in a source (`files-and-grants`).
```contract
state units = "C" persist
```
### colour
Keep default accents and controls. Use roles like `label`, `secondary-label`, `secondary-background`, `secondary-fill`, `system-red`. Avoid hex.
```contract
main:
  text("Total", color="-exact-secondary-label")
  view(padding=12, background-color="-exact-secondary-background"):
    text("Over", color="-exact-system-red")
```
### reading and writing data
Share HTTP via `api`. Match `Outcome` (`Ok`, `Pending`, `Failed`, `Idle`). `then act` runs on success. `added is Pending` guards retries. `parallel` runs both.
```contract
type Reply = { ok: bool }
api store:
  url "https://api.example/items"
  source items() -> string[]:
    method "GET"
  source add(name: string) -> Reply:
    method "POST"
resource items = store.items()
mutation added as shape Reply refreshes items
action save:
  send added = store.add("Milk")
column:
  match items:
    Ok(xs):
      text(xs.join(", "))
    Pending:
      text("Loading…")
    Failed(e):
      text(e.message)
```
### a dated record
Read the clock on write (`performanceNow()` restarts at 0); `"iso"` is the day key, `formatDay` formats Today/Yesterday. Tests pin `epoch` and `time-zone`.
```contract
type Time = { epochAtZero: number, utcOffset: number }
state days = []
resource time = exactTime() as shape Time
action log:
  let at = time.epochAtZero + performanceNow()
  days = days.concat([formatDate(at, time.utcOffset, "iso")])
```
### a test, and verify
Tests start empty. `clock data`/`settle` land replies/transitions; `reload` keeps storage. `exact test` runs them; `exact verify` walks screens, URLs and replies (`--depth`, `--states`).
```contract-test
test "a pick survives a relaunch":
  tap "pick"
  clock data
  reload
  expect text "n" == "1"
```
### composing a screen
One focal point. Emphasis is `buttonStyle="filled"`, not paint. Search: `input(type="search")` in `header`. Forms use `grouped-form`; empty lists use `EmptyState` with its `button` indented under `:`.
```contract
use SummaryCard from "exact:content"
column(gap=16, padding=16):
  SummaryCard(label="Streak", value="12", detail="days in a row", progress=none, symbol=none)
  button("Log today", buttonStyle="filled")
```
