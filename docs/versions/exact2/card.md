Look up: `contract vocab <name> …`; list: `--all`.

functions: call -> result
xs.at(i) -> option<T>  (-1 is last)
atan2(y, x) -> number
back(router) -> Router
calendarDiff(from, to, "years"|"months") -> option<number>  (whole; YYYY-MM-DD)
cbrt|exp|sqrt(x) -> number
ceil|floor(n) -> number
xs.concat(ys) -> T[]
cos|sin(rad) -> number
cssValue|encodeRouteSegment|encodeURIComponent|escapeHtml(text) -> string
depth(router) -> number
elementFromPoint(x, y) -> option<string>
elementsFromPoint(x, y) -> string[]
text.endsWith(suffix) -> bool
xs.filter(x => bool) -> T[]
first(xs) -> option<T>
xs.flat() -> T[]
foldAccents(text) -> string  (strip accents)
formatDate(msOrDayKey, offset, "medium"|"month-year"|"month-day"|"weekday"|"weekday-short"|"weekday-narrow"|"month"|"month-short"|"iso") -> string
formatDay(then, now, offset, "day"|"day-time"|"list"|"section") -> string  (Today)
formatDecimal(units, digits) -> string  (cents to "12.34"; literal digits)
formatNumber(n, "currency", code) | formatNumber(n, "decimal", digits?) | formatNumber(n, "compact"|"percent") -> string
formatShortcut(chord) -> string  (⇧⌘O or Ctrl+Shift+O; empty on server)
formatTime(ms, offset, "short"|"2-digit"|"iso") -> string  (2:13 PM; offset: min east of UTC)
fragment|shareId(entry) -> string
frame(id) -> Geometry  (action)
go|open|push|replace(router, location) -> Router
s.includes(x) -> bool  (text or list)
s.indexOf(x) -> number  (-1 for none)
s.isEmpty() -> bool
xs.join(sep) -> string
s.length -> number  (text or list)
xs.map(x => U) -> U[]
max|min(a, b) -> number
measure("id") -> Geometry  (action)
params(router, parameterName) -> string[]
parseNumber(text) -> option<number>  (none for "12px")
performanceNow() -> number  (ms since launch)
querySelectorAll(selector) -> string[]
range(n) -> number[]
rangeFrame(id, start, end) -> Geometry  (action)
text.replaceAll(find, with) -> string
round(n) -> number  (half up)
scrollMetrics(id) -> option<ScrollMetrics>  (action)
searchParam(entry, name) -> string
select(router, tabName) -> Router
sharedFiles(entry, name) -> SharedFiles
s.slice(start, end?) -> text|list
sortBy(xs, x => key, "desc"?) -> T[]  (stable)
text.split(separator) -> string[]
stack(router) -> Entry[]
text.startsWith(prefix) -> bool
sum(xs) -> number
t("key", name=value) -> string  (localized)
n.toFixed(digits) -> string
text.toLowerCase() -> string
top(router) -> Entry
x.toString() -> string
text.toUpperCase() -> string
text.trim() -> string
pending(resourceOrMutation)  current(resource)  failed(resourceOrMutation)  failure(resourceOrMutation)  path("route", args…)  empty(field=value, …)  some(expr)  DeclaredShape(field=value, …)

tags: attributes; on events. Every tag also takes CSS style attributes and colour roles (`contract vocab <style>`)
view box row column main nav article aside section header footer hr table caption thead tbody tfoot tr th td dl dt dd: id testId role title tabindex aria-live; on press hover key keyup focus blur contextmenu dblclick
text "…": markup; on selectionchange
image "…": alt decoding; on load
button: disabled buttonStyle destructive; on press
link: href; on press
input textarea: value placeholder maxlength inputmode enterkeyhint autocomplete autocapitalize autocorrect spellcheck writingsuggestions autofocus disabled readonly emojiPicker; on input change select selectionchange beforeinput compositionstart compositionend
input: type min max step checked name accept multiple keyboardDoneButton; on submit
textarea: rows markup
select: value disabled; on change
option "…": value
time: datetime format
progress: value max start end
list: listStyle appearance virtualized refreshing scroll-start; on reachstart reachend visiblerangechange refresh
scroll: scrollTop scrollZoom navigationScroll keyboardDismissMode; on scroll scrollend
dialog: closedby; on cancel close

parts: use X from "exact:content"; an option is none or some(…)
SummaryCard(label="Streak", value="12", detail="days in a row", progress=some(0.4), symbol=some("symbol:star"))
StatBar(label="Protein", value="82 g", fraction=0.7, tint=none)
RingProgress(label="Steps", value="6,200", fraction=0.62, tint=none)
DoneMark(caption="Mon", done=true)
EmptyState(symbol="symbol:sparkles", title="No habits yet", message="Add one to start a streak.")
RowText(title="Oat milk", detail="2 in stock", value=some("$3.50"))
Badge(label="Full", tint=some("-exact-system-orange"))
RoundButton(label="Start", tint=some("-exact-system-green"), press=toggle, disabled=false, testId="start")
AnswerTile(label="Paris", status="idle", press=pick("Paris"), testId="answer-paris")

test steps (app.test.contract, docs/contract-grammar.md)
tap "id" [contextmenu/dblclick] [at <x> <y>]
type "id" "text", type "id" key "Enter"
tap "@browser" dismissed, type "@date" "…"
expect text "id" == "…"
expect name "id" == "…"
expect tree has "id" (missing) · expect disabled "id" (enabled) · expect focused "id" · expect state draft == ""
clock data · clock settle · clock +5000 · reload
tap "intro" drag 0 -170 over 400 hold 200
rotate <orientation>
back
presence allow (cancel, fail, lockout, invalidated)
fail, pass, hold, release fetch/source · drop stream
answer fetch, answer stream, pass stream, answer source
request POST "/items" {…} as grace expect 409
size 390x844, at "/item/7#moves", epoch, time-zone, locale, seed, before data

ops:
tree [<target>|--ax] · logs · layout|perf [<target>] · resize <w>x<h> · rotate <orientation> · background <ms> · close · back
state [<name>] [--full]  a state, resource or field, dotted: groceries.0.done; >8 KB: sizes
tap <target> [contextmenu|hover|drag <dx> <dy>|down|…] · tap up (testId, exact text or label)
type <target> <text>|key <Name>  (a select, date or checkbox: its value)
clock data|settle|held|+<ms> [real]  replies · transitions · push
check [dark|both] · screenshot <png> [over <ms> every <ms>] [window]  window: bars · --device captures display
screenshot <png> compare <ref> · prefer <feature> <value> · fail|pass fetch <prefix>

how (snippets compile)
a second screen, a sheet: Use a route per screen. Sheets set `navigationPresentation="modal"`; Cancel uses `navigationBack` id (`pattern list-detail`).
  routes nav
    home "/"
      edit "/edit"
  action open
    nav = push(nav, "/edit")
  action back
    nav = back(nav)
  action save
    nav = back(nav)
  main navigationKey=`${top(nav).id}` navigationBack="back"
    for e in stack(nav) key=e.id
      if e.name == "home"
        column navigationKey=`${e.id}` position="absolute" inset=0
          header
            text "Notes" role="heading" aria-level=1
            button press=open
              text "New"
      if e.name == "edit"
        column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0
          header
            button id="back" press=back aria-label="Cancel"
              image "symbol:close"
            text "New" role="heading"
            button press=save buttonStyle="bordered-prominent" aria-label="Save"
              image "symbol:checkmark"
a confirmation: Confirm destructive actions: `aria-label` asks, `press` acts, `command="close"` closes (Cancel omits `press`); or `showModal(id)`.
  state n = 1
  action remove
    n = 0
  button commandfor="remove" command="show-modal"
    text "Remove"
  dialog id="remove" role="alertdialog" aria-label="Delete it?"
    button press=remove destructive=true commandfor="remove" command="close"
      text "Delete"
    button commandfor="remove" command="close"
      text "Cancel"
a timer: `every(ms, action)` repeats; `after(ms, action)` runs once. Options: `wait=frame|update|scrollend|idle`, `max=ms`, `tolerance=ms`.
  state now = 0
  task tick mount
    every(1000, step)
  action step
    now = performanceNow()
  text `${now}`
keeping a value: `persist`: root `state` (number/string/bool, option or list), ≤16 KB. Records go in a source (`files-and-grants`).
  state units = "C" persist
colour: Leave accent unsaid (brand: app.forma) and controls unpainted; elsewhere use a role (follows scheme): text `label`/`secondary-label`, card `secondary-background`, fill `secondary-fill`, hue `system-red`… No hex.
  main
    text "Total" color="-exact-secondary-label"
    view padding=12 background-color="-exact-secondary-background"
      text "Over" color="-exact-system-red"
reading and writing data: app.ts's `loadItems`, `addItem` match their shape; refusals reply (`ok: false`), never throw. `then act` after `refreshes` runs on ok; `pending(added)` guards resends, `parallel` runs both.
  shape Reply
    ok: bool
  resource items = loadItems() as shape string[] else empty()
  mutation added as shape Reply refreshes items
  action add
    send added = addItem("Milk")
  text items.join(", ")
a dated record: Writes read the clock, not ticked `now`; `performanceNow()` restarts at 0. `"iso"` keys days as text; `formatDay(at, now, …)` labels them. Tests pin `epoch` and `time-zone`.
  shape Time
    epochAtZero: number
    utcOffset: number
  state days = []
  resource time = exactTime() as shape Time
  action log
    let at = time.epochAtZero + performanceNow()
    days = days.concat([formatDate(at, time.utcOffset, "iso")])
a test, and verify: Fresh store per test; `reload` keeps it. `clock data` lands replies, `clock settle` ends motion. `bun exact.mjs verify` checks ends and relaunches (`verify ios` last; keep receipt and `--shots <dir>`).
  test "a pick survives a relaunch"
    tap "pick"
    clock data
    reload
    expect text "n" == "1"
composing a screen: One focal point; use parts, filled buttons, header search (`grouped-form`), buttons in `EmptyState`.
  use SummaryCard from "exact:content"
  column gap=16 padding=16
    SummaryCard(label="Streak", value="12", detail="days in a row", progress=none, symbol=none)
    button buttonStyle="filled"
      text "Log today"

rules
- After captured args, fields/selects/dates pass text; checkboxes/switches bools; ranges numbers; `press`/`submit` none. `change=set(i.id)` calls `set(id, payload)`.

```contract
component App
  state low = ""
  state on = false
  action setLow(v: string)
    low = v
  action setOn(b: bool)
    on = b
  view
    column
      input value=low input=setLow inputmode="decimal" min=-40 aria-label="Low"
      input type="checkbox" checked=on change=setOn aria-label="On"
```
- `select value=v change=set` holds `option "Label" value="x"`. Tabs: a `row role="tablist"` of `button role="tab" aria-controls="panel-x" aria-selected=… press=…`, each panel a `column role="tabpanel" id="panel-x"`; `routes nav`, `tab`, `select(nav, name)`.
- `min`, `max`, `step` are numbers; with `inputmode="decimal"` a negative `min` gives the pad a ± key.
- Screen readers announce mounted `text role="status"` or `"alert"` changes (`vocab live`).
- Not in Contract: abs pow sort reduce find some every contains padStart parseInt.
idioms with code: viewport-and-container-units bluetooth scroll loading plural choice select screen notfound modal confirm date persist forget swipe task mutation resource transient source match switch for if let fn shape props derive action stepper gradients menu search menubar ::placeholder ::backdrop view-transition glass bar-buttons haptics symbol-effect status-bar live toast titlebar share showFile use members svg env edges safe-area var media css cache rtl :active
symbol roles ("symbol:<role>"; * has a <role>-fill; symbol:sf/<name> is Apple-only): back close compose add microphone send search copy select-text more delete forward home* person* messages notifications* settings repeat activity bookmark* document select* reorder list cart sort filter heart* reply share ellipsis photo play* pause* skip-back-15 skip-forward-15 skip-back-30 skip-forward-30 speaker speaker-mute moon pin link checkmark forward-chevron at hashtag follow sign-out quote feeds calendar book layers lock people stop* circle alert* minus-circle pencil waveform info* camera star* minus chart sparkles refresh menu adjust chooser download install open-app download-pending package mail emoji translate bag* phone smartphone article radio running walking stopwatch timer history ruler speed location* location-off* skip-next* finish globe sim-card*
