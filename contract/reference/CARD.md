# Contract lookup card

`contract vocab` prints this card: the functions, tags, parts, test steps, session commands and short how-tos of Contract. Run `contract vocab <name>` for one entry and `contract vocab --all` for every table. Generated from the compiler's tables; do not edit.

````text
Look up: `contract vocab <name> …`; list: `--all`.

functions: call -> result
  xs.at(i) -> T?  (-1 is last)
  back(router) -> Router
  calendarDiff(from, to, "years"|"months") -> number?  (whole; YYYY-MM-DD)
  ceil(n) -> number
  xs.concat(ys) -> T[]
  cos(rad) -> number
  depth(router) -> number
  elementFromPoint(x, y) -> option<string>
  elementsFromPoint(x, y) -> string[]
  encodeRouteSegment(text) -> string
  encodeURIComponent(text) -> string
  text.endsWith(suffix) -> bool
  escapeHtml(text) -> string
  xs.filter(x => bool) -> T[]
  first(xs) -> T?
  xs.flat() -> T[]
  floor(n) -> number
  formatDate(msOrDayKey, offset, "medium"|"month-year"|"month-day"|"iso") -> string
  formatDay(then, now, offset, "day"|"day-time"|"list"|"section") -> string  (Today)
  formatDecimal(units, digits) -> string  (cents to "12.34"; literal digits)
  formatNumber(n, "compact"|"decimal"|"percent"|"currency", "USD"|digits) -> string  (1,234.5; 26%)
  formatTime(ms, offset, "short"|"2-digit") -> string  ("2:13 PM"; offset: min east of UTC)
  fragment(entry) -> string
  frame(id) -> Geometry  (action)
  go(router, location) -> Router
  s.includes(x) -> bool  (text or list)
  s.indexOf(x) -> number  (-1 for none)
  s.isEmpty() -> bool
  xs.join(sep) -> string
  s.length -> number  (text or list)
  xs.map(x => U) -> U[]
  max(a, b) -> number
  measure("id") -> Geometry  (action)
  min(a, b) -> number
  open(router, location) -> Router
  params(router, parameterName) -> string[]
  parseNumber(text) -> option<number>  (none for "12px")
  performanceNow() -> number  (ms since launch)
  push(router, location) -> Router
  querySelectorAll(selector) -> string[]
  range(n) -> number[]
  rangeFrame(id, start, end) -> Geometry  (action)
  replace(router, location) -> Router
  text.replaceAll(find, with) -> string
  reset(r, url) -> Router
  round(n) -> number  (half up)
  searchParam(entry, name) -> string
  select(router, tabName) -> Router
  sharedFiles(entry, name) -> SharedFiles
  sin(rad) -> number
  s.slice(start, end?) -> text|list
  sortBy(xs, x => key, "desc"?) -> T[]  (stable)
  text.split(separator) -> string[]
  stack(router) -> Entry[]
  text.startsWith(prefix) -> bool
  sum(xs) -> number
  t("key", name=value) -> string  (localized)
  n.toFixed(digits) -> string  (literal digits)
  text.toLowerCase() -> string
  top(router) -> Entry
  x.toString() -> string
  text.toUpperCase() -> string
  text.trim() -> string
  pending(subject)  current(resourceOrCollection)  failed(subject)  failure(subject)  path("route", args…)  empty(field=value, …)  some(expr)  DeclaredShape(field=value, …)

tags: attributes; on events. Every tag also takes CSS style attributes and colour roles (`contract vocab <style>`)
  view box row column main nav article aside section header footer hr table caption thead tbody tfoot tr th td dl dt dd: id testId role title tabindex; on press hover keydown keyup focus blur contextmenu dblclick
  text "…": markup; on selectionchange
  image "…": alt; on load
  button: disabled buttonStyle destructive; on press
  link: href; on press
  input: value type inputmode min max step maxlength placeholder enterkeyhint autocomplete autocapitalize autofocus disabled readonly checked name accept multiple; on input change submit select selectionchange beforeinput
  textarea: value placeholder maxlength enterkeyhint; on input change select selectionchange beforeinput
  select: value disabled; on change
  option "…": value
  time: datetime format
  progress: value max start end
  list: listStyle virtualized refreshing scroll-start; on reachstart reachend refresh
  scroll: scrollTop navigationScroll keyboardDismissMode; on scroll scrollend
  dialog: closedby; on cancel close

parts: use X from "exact:content"; an option is none or some(…)
  SummaryCard(label="Streak", value="12", detail="days in a row", progress=some(0.4), symbol=some("symbol:star"))
  StatBar(label="Protein", value="82 g", fraction=0.7, tint=none)
  RingProgress(label="Steps", value="6,200", fraction=0.62, tint=none)
  DoneMark(caption="Mon", done=true)
  EmptyState(symbol="symbol:sparkles", title="No habits yet", message="Add one to start a streak.")
  RowText(title="Oat milk", detail="2 in stock", value=some("$3.50"))
  Badge(label="Requested", tint=some("#fdf1d8"), ink=some("#8a5800"))
  RoundButton(label="Start", tint=some("-exact-system-green"), press=toggle, disabled=false, testId="start")
  AnswerTile(label="Paris", status="idle", press=pick("Paris"), testId="answer-paris")

test steps (app.test.contract; every other form: contract/reference/docs/contract-grammar.md)
  expect refusal "saved"
  tap "id" (… contextmenu)
  type "id" "text", type "id" key "Enter"
  expect text "id" == "…"
  expect name "id" == "…"
  expect tree has "id" (missing) · expect disabled "id" (enabled) · expect focused "id" · expect state draft == ""
  clock data · clock settle · clock +5000 · reload
  expect layout "row" top == layout "header" bottom + 8 within 0.5
  size 320x480, resize 500x600
  back
  fail fetch "<prefix>", pass fetch …
  request POST "/items" {…} as grace expect 409
  at "/item/7#moves", epoch, time-zone, locale, seed, before data

ops: exact <verb> [web|ios] drives the app's session; a target is a test id
  open <url> · press <target> · type <target> --text <text> · back · scroll <target> --to end
  show [<target>] · requests · answer <ticket> --body <file>|--failed <why> · clock +<ms>|settle
  wait [<target>] --shows <text> --within <ms> · why <subject> · inspect [<target>] · reopen <checkpoint> · close
  no host: record · checkpoint · test · verify [--depth <n>] [--states <n>]

how (snippets compile)
a second screen, a sheet: Use routes. Sheets use `navigationPresentation="modal"`. Match Cancel to `navigationBack` (`pattern list-detail`).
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
a confirmation: Confirm via `aria-label`. Use `press` + `command="close"`, omit `press` for Cancel. Open via `command="show-modal"` or `showModal(id)`.
  state n = 1
  action remove:
    n = 0
  button("Remove", commandfor="remove", command="show-modal")
  dialog#remove(role="alertdialog", aria-label="Delete it?"):
    button("Delete", press=remove, destructive=true, commandfor="remove", command="close")
    button("Cancel", commandfor="remove", command="close")
a timer: `every(ms, act)` repeats. `after(ms, act)` runs once. See `vocab timers` for `wait=frame|update|scrollend|idle`, `max`, `tolerance`.
  state now = 0
  task tick mount:
    every(1000, step)
  action step:
    now = performanceNow()
  text(`${now}`)
keeping a value: Root `state` ≤16 KB (number/string/bool or option/list thereof). Store records in a source (`files-and-grants`).
  state units = "C" persist
colour: Keep default accents and controls. Use roles like `label`, `secondary-label`, `secondary-background`, `secondary-fill`, `system-red`. Avoid hex.
  main:
    text("Total", color="-exact-secondary-label")
    view(padding=12, background-color="-exact-secondary-background"):
      text("Over", color="-exact-system-red")
reading and writing data: Share HTTP via `api`. Match `Outcome` (`Ok`, `Pending`, `Failed`, `Idle`). `then act` runs on success. `added is Pending` guards retries. `parallel` runs both.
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
a dated record: Read the clock on write (`performanceNow()` restarts at 0); `"iso"` is the day key, `formatDay` formats Today/Yesterday. Tests pin `epoch` and `time-zone`.
  type Time = { epochAtZero: number, utcOffset: number }
  state days = []
  resource time = exactTime() as shape Time
  action log:
    let at = time.epochAtZero + performanceNow()
    days = days.concat([formatDate(at, time.utcOffset, "iso")])
a test, and verify: Tests start empty. `clock data`/`settle` land replies/transitions; `reload` keeps storage. `exact test` runs them; `exact verify` walks screens, URLs and replies (`--depth`, `--states`).
  test "a pick survives a relaunch":
    tap "pick"
    clock data
    reload
    expect text "n" == "1"
composing a screen: One focal point. Emphasis is `buttonStyle="filled"`, not paint. Search: `input(type="search")` in `header`. Forms use `grouped-form`; empty lists use `EmptyState` with its `button` indented under `:`.
  use SummaryCard from "exact:content"
  column(gap=16, padding=16):
    SummaryCard(label="Streak", value="12", detail="days in a row", progress=none, symbol=none)
    button("Log today", buttonStyle="filled")

rules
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
idioms with code (vocab <name>): scroll loading plural choice select screen notfound modal confirm date persist swipe task mutation resource source match for if let fn shape props derive action stepper gradients menu search menubar ::placeholder glass bar-buttons haptics status-bar toast titlebar share use members svg env safe-area var media css cache rtl data pages
symbol roles: back close compose add microphone send search copy select-text more delete forward home person messages notifications settings repeat activity bookmark document select reorder list cart sort filter heart reply share ellipsis photo play pause skip-back-15 skip-forward-15 skip-back-30 skip-forward-30 speaker speaker-mute moon pin link checkmark forward-chevron at hashtag follow sign-out quote feeds calendar book layers lock people stop circle alert minus-circle pencil waveform info camera star minus chart sparkles refresh menu adjust chooser download install open-app download-pending package mail emoji translate bag phone smartphone article radio history; with a <role>-fill: bookmark select heart home notifications person play pause stop star alert info bag
````
