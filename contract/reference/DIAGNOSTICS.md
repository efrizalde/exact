# Compiler diagnostic reference

For a [`check.finding`](../../diag/REFERENCE.md#check.finding) message such as `[type-unknown-name] unknown name`, look up the ID in brackets. In the output of `contract build app.contract --json`, look for the `id` field. If `exact check` reports the ID directly, as it does for `analyze-read-after-assign`, see the [diagnostic reference](../../diag/REFERENCE.md#compiler).

This reference is generated from `contract/corpus/rejects.txt`. Each entry shows the first example for that ID and the report from compiling the source text or baking the first frame. The report includes the line and column when available.

Choose a section by ID prefix.

- [Syntax](#syntax): `syntax-*`
- [Types](#types): `type-*`
- [Analysis](#analysis): `analyze-*`
- [Routes](#routes): `route-*`
- [Lowering](#lowering): `lower-*`
- [Imports and blocks](#imports-and-blocks): `contract-*`
- [First frame](#first-frame): `bake-*`

## Syntax

### `syntax-expression-depth`

```contract
component A:
  derive d = (((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((1)))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))
  view:
    text "a"
```

```text
2:78 [syntax-expression-depth] expressions nest more than 64 deep here: name the inner ones with `derive`
```

### `syntax-unquoted-length`

```contract
component A:
  view:
    column width=10foo:
      text "a"
```

```text
3:18 [syntax-unquoted-length] `width=10foo` needs quotes: a value with a unit is a string, `width="10foo"` (a bare number is pixels)
```

### `syntax-missing-prop`

```contract
component A:
  view:
    B()
component B:
  props:
    label: string
  view:
    text label
```

```text
3:5 [syntax-missing-prop] `B` needs `label`
```

### `syntax-writes-clause`

```contract
component A:
  state n = 1
  action bump writes n:
    n = 2
  view:
    text "a"
```

```text
3:15 [syntax-writes-clause] `bump`'s effects are inferred from its body: delete the `writes` clause
```

### `syntax-child-request-place`

```contract
type S = {
  id: string,
}
component A:
  state ks = ["a"]
  view:
    column:
      for k in ks key=k:
        Row()
component Row:
  resource s = s() as shape S
  view:
    text s.id
```

```text
9:9 [syntax-child-request-place] `Row` owns a request (a `resource` or `mutation`), and this use sits in a `for` row, an optional `match` arm or a tab panel, whose instances no root row can own yet: use `Row` outside them or under an `if` or a view `match` arm, or declare the request in the root and pass its value and the actions that send it as props
```

### `syntax-persist-derive`

```contract
component A:
  state x = 1
  derive d = x persist
  view:
    text "a"
```

```text
3:16 [syntax-persist-derive] a derive is recomputed from what it reads, so `derive d` has nothing to keep: write `persist` on the `state` it reads
```

### `syntax-task-start`

```contract
component A:
  state n = 1
  action tick:
    n = n + 1
  task t:
    after(60, tick)
  view:
    text "a"
```

```text
5:9 [syntax-task-start] `task t` starts at `mount`, or while a condition holds: `when cond`, `when cond key=expr` or `key=expr`
```

### `syntax-missing-provide`

```contract
component App:
  view:
    column:
      Label(text="a")
component Label:
  props:
    text: string
  inject:
    accent: string
  view:
    text text color=accent
```

```text
4:7 [syntax-missing-provide] `Label` injects `accent`, and no component above this use provides it: in this component or one that uses it, write a `provide` section with `accent = …` indented under it
```

### `syntax-provide-in-view`

```contract
component App:
  view:
    column:
      provide accent = "#fff":
        Label()
component Label:
  inject:
    accent: string
  view:
    text accent
```

```text
4:7 [syntax-provide-in-view] `provide` is a component section, not a view node: write `provide` beside `props` and `inject`, with `accent = …` (or `accent` alone, for the value of that name) indented under it; it reaches the component's whole view
```

### `syntax-no-slot`

```contract
component App:
  view:
    column:
      Plain():
        text "under"
component Plain:
  view:
    text "plain"
```

```text
5:9 [syntax-no-slot] `Plain` declares no `slot`, so nothing can be indented under it
```

### `syntax-children-without-slot`

```contract
component App:
  view:
    column:
      children
```

```text
4:7 [syntax-children-without-slot] `children` belongs in a component that declares `slot`
```

### `syntax-expected-step`

```contract
test "t":
  jump "a"
component A:
  view:
    text "a"
```

```text
2:3 [syntax-expected-step] expected `tap`, `type`, `pick`, `clock`, `fold`, `rotate`, `keyboard`, `await`, `resize`, `reload`, `close`, `back`, `screenshot`, `prefer`, `request`, `expect`, or a launch line (`size`, `stored`, `epoch`, `time-zone`, `locale`, `seed`, `fresh`, `before data`), found `jump`
```

### `syntax-empty-block`

```contract
component A:
  view:
    if true:
    text "always"
```

```text
3:5 [syntax-empty-block] `if` needs a non-empty indented body
```

### `syntax-duplicate-declaration`

```contract
component A:
  props:
    a: string
  props:
    b: string
  view:
    text "a"
```

```text
4:3 [syntax-duplicate-declaration] component section `props` is declared twice; first declared at 2:3
```

### `syntax-contract-block`

```contract
component A:
  contract:
    has text "first"
  view:
    text "a"
```

```text
2:3 [syntax-contract-block] a component's `contract` section is not part of Contract: write the assertions as `test` blocks in `app.test.contract` (LLP 1017 P7)
```

### `syntax-continuation-indent`

```contract
component A:
  view:
    column gap=8:
      text "a"
    width=40
```

```text
5:5 [syntax-continuation-indent] `width=` continues an element's attributes only on a line indented deeper than the element's; a child begins with a tag or component name
```

### `syntax-named-argument`

```contract
component App:
  view:
    canvas surface=world(seed: 7)
```

```text
3:30 [syntax-named-argument] named arguments use `seed=value`, not `seed: value`
```

### `syntax-call-cycle`

```contract
component A:
  state n = 1
  action go:
    n = 2
    go()
  view:
    button press=go:
      text "a"
```

```text
5:5 [syntax-call-cycle] calling `go` comes back to an action already on the way: go → go; an action never calls itself, directly or through others
```

### `syntax-call-target`

```contract
component App:
  state n = 1
  view:
    Child(cb=n + 1)
component Child:
  props:
    cb: action
  state m = 0
  action go:
    cb()
  view:
    button press=go:
      text "a"
```

```text
4:14 [syntax-call-target] `cb` is called by an action, so it must name an action, as `cb=act` or `cb=act(args)` does
```

### `syntax-keyframe-selector`

```contract
keyframes grow:
  halfway opacity=1
component A:
  view:
    text "a"
```

```text
2:3 [syntax-keyframe-selector] a keyframe starts with `from`, `to` or a percentage (`50%`), found `halfway`
```

### `syntax-method-call`

```contract
component A:
  resource xs = xs() as shape number[]
  view:
    text xs.reduce(x => x * 2).toString()
```

```text
4:13 [syntax-method-call] `.reduce(…)` is a method call: `reduce` is refused (LLP 1017.003): a total is `sum(xs)`, or `sum(xs.map(x => …))` over a field; compute any other fold in the data source and hand the view the result
```

### `syntax-method-form`

```contract
component A:
  state s = " a "
  view:
    text trim(s)
```

```text
4:10 [syntax-method-form] write `s.trim()`: `trim` is called on its value, as the web's method is
```

### `syntax-method-shadowed`

```contract
fn trim(s: string) -> string = "x"
component A:
  state s = " a "
  view:
    text s.trim()
```

```text
5:12 [syntax-method-shadowed] rename this file's `trim`: `.trim(…)` is the built-in method, as in TypeScript, where a function named `trim` never replaces it
```

### `syntax-list-type`

```contract
type S = {
  xs: list<number>,
}
component A:
  view:
    text "a"
```

```text
2:7 [syntax-list-type] write `number[]`: a list type is `T[]`, as in TypeScript
```

### `syntax-map-view`

```contract
component A:
  resource xs = xs() as shape string[]
  view:
    column:
      map(xs, x => text x)
```

```text
5:7 [syntax-map-view] `map` makes a value, not view nodes: repeat children with `for x in xs key=x.id` (LLP 1017.003)
```

### `syntax-view-keyword`

```contract
component A:
  state n = 0
  view:
    when n > 0:
      text "a"
```

```text
4:5 [syntax-view-keyword] a view chooses with `if`: write `if <condition>:`, and `elif` for `else when`
```

### `syntax-match-default`

```contract
component A:
  state name = "b"
  derive label = match name { case "a" => "first", else => "other" }
  view:
    text label
```

```text
3:52 [syntax-match-default] write `case _ =>` for the default match arm
```

### `syntax-else-keyword`

```contract
component A:
  state n = 0
  action a:
    if n > 0:
      n = 1
    else when n < 0:
      n = 2
  view:
    text "a" press=a
```

```text
6:10 [syntax-else-keyword] write `elif`
```

### `syntax-callback-view`

```contract
component A:
  resource xs = xs() as shape string[]
  view:
    text xs.map(x => text x).join("")
```

```text
4:22 [syntax-callback-view] a callback returns one value, not a view node: repeat children with `for x in xs key=x.id` under their parent
```

### `syntax-expected-statement`

```contract
component A:
  state on = false
  action play:
    on = true
  action toggle:
    play
  view:
    button "t" press=toggle
```

```text
6:5 [syntax-expected-statement] write `play()` to call the action or command `play`; a name alone is not a statement (`play = expr` assigns a state)
```

### `syntax-resource-for-with`

```contract
type G = {
  phase: string,
}
component A:
  state urls = ["a"]
  resource got = receive(u) for u in urls with "x" as shape G
  view:
    text "a"
```

```text
6:43 [syntax-resource-for-with] a resource over a list takes no `with`: write the context among the call's arguments
```

### `syntax-resource-for-else`

```contract
type G = {
  phase: string,
}
component A:
  state urls = ["a"]
  resource got = receive(u) for u in urls as shape G else empty()
  view:
    text "a"
```

```text
6:54 [syntax-resource-for-else] a resource over a list takes no `else`: each element shows its shape's zero until its answer
```

## Types

### `type-unknown-name`

```contract
component A:
  view:
    text missing
```

```text
3:10 [type-unknown-name] unknown name `missing`
```

### `type-unknown-field`

```contract
type S = {
  a: string,
}
component A:
  resource s = s() as shape S
  view:
    text s.b
```

```text
7:12 [type-unknown-field] `S` has no field `b`; available fields: `a`; did you mean `a`?
```

### `type-arity`

```contract
component A:
  view:
    text formatTime(1, 2)
```

```text
3:10 [type-arity] `formatTime` takes 3 argument(s), given 2; expected `formatTime(number, number, "short" | "2-digit")`
```

### `type-argument`

```contract
component A:
  view:
    text formatTime("no", 0, "short")
```

```text
3:21 [type-argument] argument 1 of `formatTime` expects `number`, given `string`
```

### `type-format-style`

```contract
component A:
  state kind = "medium"
  view:
    text formatDate(0, 0, kind)
```

```text
4:27 [type-format-style] argument 3 of `formatDate` is one of `"medium"`, `"month-year"`, `"month-day"`, `"iso"`, written as a string literal; given an expression
```

### `type-literal-digits`

```contract
component A:
  view:
    text (1.5).toFixed(101)
```

```text
3:24 [type-literal-digits] argument 1 of `.toFixed(…)` is a whole number from 0 to 100, written as a number literal; given `101`
```

### `type-list-item`

```contract
component A:
  state xs = [1, "two"]
  view:
    text "a"
```

```text
2:18 [type-list-item] a list's items have one type: item 2 is `string`, the items before it `number`
```

### `type-operand`

```contract
component A:
  derive x = 1 + "a"
  view:
    text "a"
```

```text
2:14 [type-operand] `+` joins two strings, given `number` and `string`: write a template, `` `Total: ${n}` `` for `"Total: " + n`
```

### `type-branches`

```contract
component A:
  state on = true
  view:
    text on ? "a" : 1
```

```text
4:10 [type-branches] branches disagree: `string` and `number`
```

### `type-cannot-infer`

```contract
component A:
  state x = none
  view:
    text "a"
```

```text
2:3 [type-cannot-infer] cannot infer the type of `x`: nothing writes a value into it
```

### `type-assign`

```contract
component A:
  state n = 1
  action bad:
    n = "one"
  view:
    text "a"
```

```text
4:5 [type-assign] `n` is `number`, cannot assign `string`
```

### `type-unknown-function`

```contract
type Router = {
  label: string,
}
component App:
  resource value = loadRouter() as shape Router
  derive invalid = open(value, "/")
  view:
    text "home"
```

```text
6:20 [type-unknown-function] declare `routes` to use `open`
```

### `type-each-list`

```contract
component A:
  state n = 1
  view:
    for x in n key=x:
      text "a"
```

```text
4:14 [type-each-list] `for` needs a list, given `number`
```

### `type-match-subject`

```contract
component A:
  state n = 1
  view:
    match n:
      some(x):
        text "a"
      none:
        text "b"
```

```text
4:11 [type-match-subject] `match` needs an option, given `number`
```

### `type-prop`

```contract
component A:
  view:
    B(label=1)
component B:
  props:
    label: string
  view:
    text label
```

```text
3:7 [type-prop] `label` expects `string`, given `number`
```

### `type-duplicate-name`

```contract
component A:
  provide:
    x = "provided"
  view:
    B(x="prop")
component B:
  props:
    x: string
  inject:
    x: string
  view:
    text x
```

```text
10:5 [type-duplicate-name] `x` is declared twice in `B` (first on line 8): its props, injects, states, derives, resources, mutations and actions share one set of names; rename one
```

### `type-provide`

```contract
component A:
  provide:
    accent = 1
  view:
    Label()
component Label:
  inject:
    accent: string
  view:
    text accent
```

```text
3:5 [type-provide] the provided `accent` is `number`, but `Label` injects `string`
```

### `type-persist-child`

```contract
component A:
  view:
    Row()
component Row:
  state open = false persist
  view:
    text "r"
```

```text
5:22 [type-persist-child] only the root's state may say `persist`: `Row` is a child, whose state lives as long as each of its instances. Keep the setting in `A` as `state open = … persist` and pass it to `Row` as a prop
```

### `type-persist-type`

```contract
type Item = {
  id: string,
}
component A:
  state items = [Item(id="a")] persist
  view:
    text "a"
```

```text
5:32 [type-persist-type] `items` is a list of records (`Item`), which is app data: keep app data in a source (a resource your data module answers and a mutation that saves it). `persist` keeps a small setting: a number, string or bool, or an option or list of those
```

### `type-derive-cycle`

```contract
component A:
  derive a = b + 1
  derive b = a + 1
  view:
    text "a"
```

```text
3:3 [type-derive-cycle] cannot infer the type of `b`: it depends on itself through other derives
```

### `type-task-gate`

```contract
component A:
  state toast = ""
  action tick:
    toast = ""
  task t when toast:
    after(60, tick)
  view:
    text "a"
```

```text
5:15 [type-task-gate] `when` takes a bool; `toast` is a string; write `toast != ""`
```

### `type-task-key`

```contract
type P = {
  x: number,
}
component A:
  state p = P(x=1)
  action tick:
    p = P(x=2)
  task t key=p:
    after(60, tick)
  view:
    text "a"
```

```text
8:14 [type-task-key] a task's `key=` is a string, number or bool, as a `for` key is; this one is P
```

### `type-now-renamed`

```contract
component A:
  state at = 0
  action stamp:
    at = now() + 7 * 86400000
  view:
    text "a"
```

```text
4:10 [type-now-renamed] `now()` is not in Contract: write `performanceNow()` for durations and timers (milliseconds since this launch of the app, restarting at 0 on every launch, the web's `performance.now()`), or `time.epochAtZero + performanceNow()` for the date, with `resource time = exactTime() as shape Clock` declared and `shape Clock` holding `epochAtZero: number`
```

### `type-condition`

```contract
component A:
  state n = 0
  action go:
    if n:
      n = 1
  view:
    text `${n}`
```

```text
4:8 [type-condition] `if` needs a bool
```

### `type-class-name`

```contract
component A:
  view:
    column class="Card":
      text "a"
```

```text
3:12 [type-class-name] `class=` names a style declared with `style Name`, or chooses between two: `class=(cond ? A : B)`
```

### `type-fn-return`

```contract
fn f(n: number) -> string = n + 1
component A:
  view:
    text f(1)
```

```text
1:29 [type-fn-return] `fn f` declares `string` but its body is `number`
```

### `type-fn-recursive`

```contract
fn f(n: number) -> number = f(n)
component A:
  view:
    text `${f(1)}`
```

```text
1:1 [type-fn-recursive] `fn f` calls itself (f → f): a fn is expanded where it is called, so it cannot recurse — a traversal is the data crate's
```

### `type-unknown`

```contract
component A:
  props:
    callback: actionfoo
  view:
    text "a"
```

```text
3:15 [type-unknown] unknown type `actionfoo`; known named types: `number`, `string`, `bool`, `unit`, `action`, `AtomEvent`, `AtomFace`, `ClipboardEvent`, `DOMRect`, `DOMRectReadOnly`, `DragDataItem`, `DragEvent`, `ExactAccount`, `ExactTime`, `Failure`, `FocusEvent`, `FrameCapture`, `FrameDownload`, `FrameNavigation`, `FrameNewWindow`, `FrameUserPrompt`, `Geometry`, `HistorySwipeEvent`, `InputEvent`, `IntersectionObserverEntry`, `KeyboardEvent`, `KeyboardGeometryEvent`, `MIDIMessageEvent`, `MarkdownSelection`, `MediaMetadata`, `MediaSessionActionDetails`, `MouseEvent`, `Picked`, `PointerEvent`, `ReorderEvent`, `ScrollDragEvent`, `ScrollEvent`, `Selection`, `TextDecorationSpan`, `TextDecorations`, `ToggleEvent`, `WheelEvent`
```

### `type-handler-payload`

```contract
component A:
  state value = 0
  action changed(next: number):
    value = next
  view:
    input change=changed
```

```text
6:11 [type-handler-payload] declare `next: string` in `changed`, and read the number with `match parseNumber(next)`: `change=` passes its captured arguments, then its payload, a `string`, which lands on `next`, declared `number`
```

### `type-shape-recursive`

```contract
type Link = {
  next: Link?,
}
component A:
  view:
    text "a"
```

```text
2:3 [type-shape-recursive] shape field `next` makes a recursive type cycle (Link -> Link); plan values are finite trees
```

### `type-source-signature`

```contract
type S = {
  a: string,
}
component A:
  resource one = same("x") as shape S
  resource two = same(1) as shape S
  view:
    text one.a
```

```text
6:3 [type-source-signature] `same` takes `number` as argument 0 here and `string` elsewhere: one source, one signature
```

### `type-haptic`

```contract
component App:
  state big = false
  action buzz:
    haptic(big ? "heavy" : "impact-light")
  view:
    button press=buzz:
      text "Buzz"
```

```text
4:18 [type-haptic] "heavy" is not a haptic kind; did you mean "impact-heavy"? `haptic(kind)` plays "selection", "impact-light", "impact-medium", "impact-heavy", "impact-soft" or "impact-rigid", or an outcome, "success", "warning" or "error"; a press plays one of the first six at touch-down, with no round trip, by `-exact-press-haptic`
```

### `type-shape-reserved`

```contract
routes nav:
  home "/"
type Entry = {
  url: string,
}
component App:
  view:
    text "home"
```

```text
3:1 [type-shape-reserved] `Entry` is declared by `routes`
```

### `type-placeholder-reads`

```contract
type S = {
  a: string,
}
component A:
  state id = "x"
  resource s = s(id) as shape S else blank(id)
  view:
    text s.a
```

```text
6:44 [type-placeholder-reads] `s`'s placeholder reads `id`: a placeholder's arguments are values, answered once at build
```

### `type-unknown-command`

```contract
component A:
  action go:
    beep("x")
  view:
    button press=go:
      text "a"
```

```text
3:5 [type-unknown-command] `beep` is not a host command; the hosts answer blur, copyText, deliveryActivate, deliveryCheck, fastSeek, focus, format, haptic, openURL, openWindow, load, requestFullscreen, exitFullscreen, requestPictureInPicture, exitPictureInPicture, reload, navigate, traverseHistory, stopLoading, captureScreenshot, openDevTools, relaunch, removeAllRanges, selectText, setSelectionRange, setRangeText, setScheme, setLocale, setRootFontSize, setPageZoom, setMode, showPicker, startTrace_EXPERIMENTAL, stopTrace_EXPERIMENTAL, showModal, showPopover, hidePopover, togglePopover, share, saveFile, showOpenFilePicker, showDirectoryPicker, showSaveFilePicker, requestPermission, scrollIntoView, scrollBy, postMessage, sendGameMessage, preventDefault, stopPropagation, observe, observeAttributes, observeError, close, setWindowOpacity, hideWindow, playSound, playSounds, stopSounds, setSounds, requestMIDIAccess, sendMIDI
```

### `type-call-arity`

```contract
component A:
  state n = 1
  action set(x: number, y: number):
    n = x + y
  action go:
    set(1)
  view:
    button press=go:
      text "a"
```

```text
6:5 [type-call-arity] `set` takes 2 argument(s), given 1
```

### `type-call-value`

```contract
component A:
  state n = 1
  action begin:
    n = 2
  action go:
    let x = begin()
    n = 3
  view:
    button press=go:
      text "a"
```

```text
6:13 [type-call-value] `begin(…)` is a call of an action: a call is a statement and returns nothing; compute values with `fn`
```

### `type-call-action-arg`

```contract
component A:
  state n = 1
  action begin:
    n = 2
  action run(what):
    n = 3
  action go:
    run(begin)
  view:
    button press=go:
      text "a"
```

```text
8:9 [type-call-action-arg] an argument of `run` is an action: a call passes values; call the action itself, or bind it where the view passes it (`go=act`)
```

### `type-share-argument`

```contract
component A:
  action go:
    share("https://example.com")
  view:
    button press=go:
      text "a"
```

```text
3:11 [type-share-argument] `share` takes named arguments: `share(title=…, text=…, url=…)`
```

### `type-file-picker-argument`

```contract
component A:
  action go:
    showSaveFilePicker("out")
  view:
    button press=go:
      text "a"
```

```text
3:5 [type-file-picker-argument] `showSaveFilePicker` takes `showSaveFilePicker(id, suggestedName)`
```

### `type-open-url-argument`

```contract
component A:
  action go:
    openURL("https://example.com", "opened", "again")
  view:
    button press=go:
      text "a"
```

```text
3:5 [type-open-url-argument] `openURL` takes the URL, then optionally the `id` of the element whose `change` hears `opened` or `failed`: `openURL(url)`, `openURL(url, "opened")`
```

### `type-permission-argument`

```contract
component A:
  action go:
    requestPermission("asked", "doc:/1/notes.md", "write")
  view:
    button press=go:
      text "a"
```

```text
3:51 [type-permission-argument] `requestPermission` takes three strings, `requestPermission("granted", path, "readwrite")`: the element whose `change` hears `granted` or `denied`, a `doc:/` path, and `"read"` or `"readwrite"`
```

### `type-save-file-argument`

```contract
component A:
  action go:
    saveFile("out", "app:/data/a.json")
  view:
    button press=go:
      text "a"
```

```text
3:5 [type-save-file-argument] `saveFile` takes three strings, `saveFile("export-file", "app:/data/export.json", "export.json")`, or the text to save, `saveFile("export-file", text=body, suggestedName="note.md")`
```

### `type-arrow-position`

```contract
component A:
  view:
    text round(x => 1).toString()
```

```text
3:16 [type-arrow-position] an arrow function is only the callback of `map`, `filter` or `sortBy`: `xs.map((item, index) => …)`, `sortBy(xs, item => key)`
```

### `type-arrow-parameters`

```contract
component A:
  resource xs = xs() as shape number[]
  view:
    text xs.map((a, a) => a).join(",")
```

```text
4:17 [type-arrow-parameters] a `map` callback takes the item and its index, two different names at most: `(item, index) => …`
```

### `type-callback-view`

```contract
component A:
  resource xs = xs() as shape string[]
  view:
    text xs.map(x => Row(label=x)).join("")
```

```text
4:22 [type-callback-view] a callback returns one value, not a view: repeat `Row` with `for x in xs key=x.id` under its parent
```

### `type-refused-idiom`

```contract
component A:
  resource xs = xs() as shape number[]
  view:
    text reduce(xs, (a, x) => a + x, 0).toString()
```

```text
4:10 [type-refused-idiom] `reduce` is refused (LLP 1017.003): a total is `sum(xs)`, or `sum(xs.map(x => …))` over a field; compute any other fold in the data source and hand the view the result
```

### `type-geometry-outside-action`

```contract
component A:
  derive h = frame("box").height
  view:
    column id="box":
      text h.toString()
```

```text
2:14 [type-geometry-outside-action] `frame` reads layout, which only an action may do: a derive, a view or a `fn` that read it would feed layout back into the tree it lays out (LLP 1051.000 D2, LLP 1039 D5)
```

### `type-data-selector`

```contract
component A:
  state count = 0
  action read:
    count = querySelectorAll("button").length
  view:
    button press=read:
      text count.toString()
```

```text
4:30 [type-data-selector] `querySelectorAll` accepts only `[data-word~="value"]` (LLP 1075.003 §9.1)
```

### `type-measure-literal-id`

```contract
component A:
  state target = "box"
  state h = 0
  action size:
    h = measure(target).height
  view:
    button press=size:
      text h.toString()
```

```text
5:17 [type-measure-literal-id] `measure`'s id is written as a string literal: the runner answers it before the action runs (LLP 1051.000 D2)
```

### `type-record-missing`

```contract
type Fields = {
  title: string,
  pinned: bool,
}
component A:
  derive f = Fields(title="a")
  view:
    text f.title
```

```text
6:14 [type-record-missing] `Fields(…)` names every field, and `pinned` is missing: a field is never defaulted; `base with { field: value }` copies the rest from `base`
```

### `type-record-unknown-field`

```contract
type Fields = {
  title: string,
}
component A:
  derive f = Fields(title="a", body="b")
  view:
    text f.title
```

```text
5:32 [type-record-unknown-field] `Fields` has no field `body`; its fields are title
```

### `type-record-duplicate`

```contract
type Fields = {
  title: string,
}
component A:
  derive f = Fields(title="a", title="b")
  view:
    text f.title
```

```text
5:32 [type-record-duplicate] `title` is given twice in `Fields(…)`
```

### `type-record-base`

```contract
type Fields = {
  title: string,
}
component A:
  state name = "a"
  derive f = name with { title: "b" }
  view:
    text f.title
```

```text
6:14 [type-record-base] `with { … }` updates a record value, given `string`
```

### `type-fn-shape-name`

```contract
type Fields = {
  title: string,
}
fn Fields(title: string) -> string = title
component A:
  view:
    text "a"
```

```text
4:1 [type-fn-shape-name] `fn Fields` has a shape's name, and `Fields(field=…)` builds that shape: pick another
```

### `type-let-shadow`

```contract
component A:
  state n = 0
  action go:
    let n = 1
  view:
    text "a"
```

```text
4:9 [type-let-shadow] `n` is already a state here: a `let` never shadows a name in scope; give the local its own name
```

### `type-let-duplicate`

```contract
component A:
  state n = 0
  action go:
    let a = 1
    let a = 2
    n = a
  view:
    text "a"
```

```text
5:9 [type-let-duplicate] `a` is already declared by the `let` on line 4: a block declares a local once; give this value its own name
```

### `type-let-reassign`

```contract
component A:
  state n = 0
  action go:
    let a = 1
    a = 2
  view:
    text "a"
```

```text
5:5 [type-let-reassign] `a` is the `let` on line 4, and a local is never reassigned: choose its value where it is bound, `let a = cond ? this : that`; or give the new value its own `let`, or make `a` a `state`
```

### `type-let-before-declaration`

```contract
component A:
  state n = 0
  action go:
    n = a
    let a = 1
  view:
    text "a"
```

```text
4:9 [type-let-before-declaration] `a` is read before the `let` on line 5 declares it: a local is visible only to the statements after it
```

### `type-set-selection-range`

```contract
component A:
  state at = 0
  action jump(k: string):
    setSelectionRange("editor", "4")
  view:
    textarea id="editor" value="text" keydown=jump
```

```text
4:5 [type-set-selection-range] `setSelectionRange("id", start, end)` or `setSelectionRange("id", start, end, "backward")`: the node's `id`, the UTF-16 offsets, and optionally `forward`, `backward` or `none`
```

### `type-sound-undeclared`

```contract
component A:
  action go:
    playSound("assets/kick.wav")
  view:
    button "go" press=go
```

```text
3:15 [type-sound-undeclared] `assets/kick.wav` is not a declared sound; declare it at the top level: `sound "assets/kick.wav"`
```

### `type-play-sound`

```contract
component A:
  action go:
    playSound(src, gain=1.5)
  state src = "assets/kick.wav"
  view:
    button "go" press=go
```

```text
3:25 [type-play-sound] `gain=1.5` is outside 0–1: a gain is a linear multiplier, 1 the file's own level
```

### `type-sequence-play`

```contract
component A:
  state on = false
  sequence s when on:
    play([])
  view:
    text "a"
```

```text
4:10 [type-sequence-play] `play` needs `bpm=` or `clock=`: `play(tracks, bpm=120, from=-4, countIn=clicks, ended=finished)`: a list of tracks, then `bpm=` (beats a minute), `from=` (the beat at the start; below 0 a count-in), `countIn=` (steps played once over `[from, 0)`), `clock=` (a MIDI input to follow instead: `bpm=` is then its tempo until enough ticks came), `clockOut=` and `ended=` by name
```

### `type-send-midi`

```contract
component A:
  action go:
    sendMIDI("out", [144, 60, 100, 62, 100])
  view:
    button "go" press=go
```

```text
3:21 [type-send-midi] byte 4 is 62, a data byte where a status byte belongs (no running status): `sendMIDI(output, [144, 60, 100], at=performanceNow() + 100)` (144 is 0x90, a note-on on channel 1): an output's `id` from `exactMIDI().outputs`, the bytes of one or more whole MIDI 1.0 messages (no running status, no SysEx), then `at=` (runner milliseconds, now if left out) by name
```

### `type-request-midi-access`

```contract
component A:
  action go:
    requestMIDIAccess(true)
  view:
    button "go" press=go
```

```text
3:5 [type-request-midi-access] `requestMIDIAccess()` takes no arguments: it asks for the MIDI ports `exactMIDI()` answers
```

### `type-child-resource`

```contract
component A:
  view:
    B()
component B:
  state on = false
  sequence s when on:
    play([], bpm=120)
  view:
    text "b"
```

```text
6:3 [type-child-resource] only the root, the root file's first component, may declare a `sequence`; `B` is a child. Move `sequence s` into the root and pass what `B` needs as props
```

### `type-prop-hides-fn`

```contract
fn pick(xs: string[], i: number) -> string = match xs.at(i) { case some(s) => s, case none => "" }
component A:
  state chosen = ""
  action go(s: string):
    chosen = s
  view:
    B(pick=go)
component B:
  props:
    pick: action
  view:
    button "b" press=pick("b")
    text pick(["a"], 0)
```

```text
10:5 [type-prop-hides-fn] rename the action prop `pick` (as in `onPick`) or `fn pick`: in `B` the call `pick(…)` at line 13 cannot be both the prop and the fn
```

### `type-handler-action`

```contract
component A:
  state v = ""
  action go(s: string):
    v = s
  view:
    B()
component B:
  view:
    button "go" press=go("x")
```

```text
9:23 [type-handler-action] `go` is an action of `A`, not in `B`'s scope: `press=` names an action of its own component or an `action` prop; pass it as one (`go: action` under `props`, `go=go` at the use) or `provide` it
```

### `type-frame-command`

```contract
component A:
  action back:
    traverseHistory("tab", "back")
  view:
    iframe "https://example.com" id="tab" partition="work"
    button "back" press=back
```

```text
3:28 [type-frame-command] `traverseHistory("frame-id", delta)`: the iframe's `id` and how far to move through its history, -1 back, 1 forward
```

### `type-resource-for-list`

```contract
type G = {
  phase: string,
}
component A:
  state url = "a"
  resource got = receive(u) for u in url as shape G
  view:
    text "a"
```

```text
6:38 [type-resource-for-list] `got`'s `for` needs a list, given `string`
```

### `type-resource-for-key`

```contract
type G = {
  phase: string,
}
type R = {
  id: number,
}
component A:
  state rows = [R(id=1)]
  resource got = receive(r.id) for r in rows as shape G
  view:
    text "a"
```

```text
9:32 [type-resource-for-key] `got`'s elements are `R`: add `key=r.<its id field>`, a string, number or bool no two elements share
```

## Analysis

### `analyze-unknown-action`

```contract
component A:
  state n = 1
  view:
    button press=n:
      text "a"
```

```text
4:12 [analyze-unknown-action] `n` is not an action
```

### `analyze-handler-arity`

```contract
component A:
  state n = 1
  action set(v: number):
    n = v
  view:
    button press=set:
      text "a"
```

```text
6:12 [analyze-handler-arity] `press=set` calls `set` with nothing; declare `action set`, or `action set(event: MouseEvent)` for its `MouseEvent`
```

### `analyze-root-props`

```contract
component A:
  props:
    x: number
  view:
    text "a"
```

```text
1:1 [analyze-root-props] the root component (the first in the file) takes no props
```

### `analyze-task-gate-clock`

```contract
component A:
  state n = 1
  action tick:
    n = n + 1
  task t when performanceNow() < 1000:
    every(60, tick)
  view:
    text "a"
```

```text
5:15 [analyze-task-gate-clock] `task t`'s gate reads `performanceNow()`. A gate is read at commits, not as the clock moves, so an `after` gated on `performanceNow()` cannot be dropped before it fires, and an `every` stops up to an interval late. Gate on state (`toast != ""`) and let `after(5000, …)` measure the time
```

### `analyze-action-arity`

```contract
component A:
  state n = ""
  action pick(id: string):
    n = id
  provide:
    press = pick
  view:
    Row()
component Row:
  inject:
    press: action
  view:
    button press=press testId="r":
      text "r"
```

```text
13:18 [analyze-action-arity] `Row.press` requires 0 (or 1, the last its `MouseEvent`) action parameter(s), but this binding to `pick` supplies 0 of its 1
  11:5: action interface declared here
  6:5: bound to `pick` here; 1 parameter(s) remain
```

### `analyze-routes-not-root`

```contract
routes nav:
  home "/"
type Shared = {
  label: string,
}
```

```text
1:1 [analyze-routes-not-root] `routes` belongs to the app's root file
```

### `analyze-sequence-clock`

```contract
component A:
  state on = false
  sequence s when on:
    play([], bpm=60 + performanceNow())
  view:
    text "a"
```

```text
4:18 [analyze-sequence-clock] `sequence s`'s `bpm` reads `performanceNow()`. `play`'s arguments are re-read at commits, not as the clock moves; the runner times each step from the beat, so say where in the pattern a step falls (`beat=`), not when
```

## Routes

### `route-duplicate`

```contract
routes nav:
  home "/"
  home "/other"
component App:
  view:
    text "home"
```

```text
3:3 [route-duplicate] duplicate route home
```

### `route-shadowed`

```contract
routes nav:
  home "/"
  person "/people/:person"
  newPerson "/people/new"
component App:
  view:
    text "home"
```

```text
4:3 [route-shadowed] an earlier pattern fully shadows newPerson
```

### `route-parent-param`

```contract
routes nav:
  home "/":
    post "/post/:post":
      edit "/edit"
component App:
  view:
    text "home"
```

```text
4:7 [route-parent-param] edit cannot supply its parent's parameters
```

### `route-pattern`

```contract
routes nav:
  home "/"
  wildcard "/posts/*"
component App:
  view:
    text "home"
```

```text
3:3 [route-pattern] invalid pattern for wildcard
```

### `route-no-match`

```contract
routes nav:
  home "/"
  notfound
component App:
  action visit:
    nav = open(nav, "/missing")
  view:
    text "home"
```

```text
6:21 [route-no-match] no route matches `/missing`
```

### `route-root`

```contract
routes nav:
  tab search "/search"
component App:
  view:
    text "search"
```

```text
2:3 [route-root] the first tab's root must be `/`, or declare `notfound`
```

### `route-unknown`

```contract
routes nav:
  home "/"
component App:
  action visit:
    nav = push(nav, path("missing"))
  view:
    text "home"
```

```text
5:21 [route-unknown] unknown path route `missing`; available routes: `home`
```

### `route-template`

```contract
routes nav:
  home "/":
    post "/post/:post"
component App:
  action visit(id: string):
    nav = push(nav, `/post/${id}`)
  view:
    text "home"
```

```text
6:21 [route-template] a computed location is `path("route", …)`, which encodes each parameter (a `/` or `%` in a template's would make another location): write `path("post", id)`
```

## Lowering

### `lower-unknown-tag`

```contract
component A:
  view:
    widget "a"
```

```text
3:5 [lower-unknown-tag] unknown tag `widget`
```

### `lower-unknown-attr`

```contract
component A:
  view:
    text "a" resizeMode="cover"
```

```text
3:14 [lower-unknown-attr] `text` has no attribute `resizeMode`; `resizeMode` is spelled `object-fit` here, the web's name (LLP 1017 §8.1)
```

### `lower-attr-tag`

```contract
component A:
  view:
    image src="picture.png"
```

```text
3:11 [lower-attr-tag] write the source as the image's first argument, `image url`: an `image` takes no `src`
```

### `lower-one-root`

```contract
component A:
  view:
    text "a"
    text "b"
```

```text
4:5 [lower-one-root] wrap the view's 2 top-level nodes (`text`, `text`) in one `column` to stack them, or one `row` to put them side by side, each node unchanged under it: the root view is exactly one node
```

### `lower-timer-literal`

```contract
component A:
  state n = 1
  action tick:
    n = n + 1
  task t mount:
    every(n, tick)
  view:
    text "a"
```

```text
6:5 [lower-timer-literal] `every` needs a literal number of milliseconds (`every(1000, …)`). For bounded retry backoff, use one gated task per step: `task retry1 when waiting and attempt == 1` with `after(250, again)`, then steps with `after(500, again)` and `after(1000, again)` (docs/contract-for-agents.md, "Retry backoff"). For a wait that follows a continuous value, gate an `every(frame, check)` task and compare `performanceNow()` with the wait; a tempo follows the transport ("Following the transport")
```

### `lower-timer-interval`

```contract
component A:
  state n = 1
  action tick:
    n = n + 1
  task t mount:
    every(0, tick)
  view:
    text "a"
```

```text
6:5 [lower-timer-interval] `every` needs a whole number of milliseconds, at least 1; given 0: a tick each display frame is `every(frame, …)`
```

### `lower-leaf-children`

```contract
component A:
  state q = ""
  action set(v):
    q = v
  view:
    input value=q change=set:
      text "inside an input"
```

```text
7:7 [lower-leaf-children] `input` cannot hold children
```

### `lower-css-shorthand`

```contract
component A:
  view:
    text:
      image "app:/a.png" vertical-align="top"
```

```text
4:41 [lower-css-shorthand] `vertical-align: top` is not implemented; an image in text takes `baseline`, `middle`, `text-top`, `text-bottom` or a length
```

### `lower-native-attr`

This example assumes `app.json` lists `ghostty-terminal` in `modules`. Without that declaration, the build reports `bake-unknown-module` first.

```contract
component A:
  view:
    ghostty-terminal testId="term" width=320 height=200 appearance="dark"
```

```text
3:57 [lower-native-attr] `appearance` on `ghostty-terminal` is a form control's row, which a native module's box never uses; a known attribute binds to the box, not the module (LLP 1024 D1), so give the module prop another name
```

### `lower-attr-value`

```contract
component A:
  view:
    column width=true:
      text "a"
```

```text
3:12 [lower-attr-value] `width=true` — a style value is a number or a string, not a bool
```

### `lower-attr-type`

```contract
component A:
  view:
    text true
```

```text
3:10 [lower-attr-type] `text` takes a string; this expression is `bool`: interpolate it in a template, `${…}`, or write `x.toString()`
```

### `lower-root-region`

```contract
component A:
  state on = true
  view:
    if on:
      text "a"
    else:
      text "b"
```

```text
4:5 [lower-root-region] the root of a view is a node; an `if`, `for`, or `match` cannot be the root (LLP 1010 §1: a keyed root could not reorder) — put it inside a `column` or a `main`
```

### `lower-scroll-unbounded`

```contract
component A:
  view:
    column:
      scroll:
        text "a"
```

```text
4:7 [lower-scroll-unbounded] `scroll` has no `height`, `max-height`, or `flex`, and its parent stacks it top to bottom, so it will grow with its content and never scroll
```

### `lower-zero-size`

```contract
component A:
  state n = 0
  action go:
    n = 1
  view:
    column:
      button press=go testId="go"
```

```text
7:7 [lower-zero-size] `button` has no children and no size, so it has zero area and nothing to press: give it children or a size
```

### `lower-unknown-class`

```contract
component A:
  view:
    column class=Card:
      text "a"
```

```text
3:12 [lower-unknown-class] `class=Card`: no `style Card` in this file
```

### `lower-style-attr`

```contract
style Card:
  padding=16 testId="card"
component A:
  view:
    column class=Card:
      text "a"
```

```text
2:14 [lower-style-attr] `testId` cannot be in `style Card`: a style holds style rows and styleable props (`backgroundMaterial`, `glassGroup`, `buttonStyle`, a list's `listStyle`) only — no `testId`, no handlers, no other props
```

### `lower-style-duplicate`

```contract
style Card:
  padding=16
style Card:
  padding=8
component A:
  view:
    column class=Card:
      text "a"
```

```text
3:1 [lower-style-duplicate] `style Card` is declared twice
```

### `lower-scheme-color`

```contract
type M = {
  prefersColorScheme: string,
}
component A:
  resource m = exactViewport() as shape M
  view:
    text "a" color=(m.prefersColorScheme == "dark" ? "#ffffff" : "#000000")
```

```text
7:23 [lower-scheme-color] `color` is chosen by `prefersColorScheme`, which costs a recommit on every appearance change and ignores the app's `setScheme`; write `color="light-dark(#000000, #ffffff)"`, which the host resolves (LLP 1034 D3)
```

### `lower-navigate-root`

```contract
component A:
  state location = ""
  action follow(url: string):
    location = url
  view:
    main navigationKey="home" navigationBack="back":
      column navigate=follow navigationKey="home":
        text "Home"
```

```text
7:7 [lower-navigate-root] `navigate` belongs to the navigation root (the first root, with navigationKey)
```

### `lower-route-place`

```contract
routes nav:
  home "/"
component A:
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      column align-items="center":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}`:
            text e.url
```

```text
1:1 [lower-route-place] this `column` has a `navigationKey` but sits at `main > column > column`; the hosts find a route only as a child of the navigation root (the app view's first element, carrying `navigationKey`) or of a linked `role="tabpanel"` in it, so this one is never shown. Put the route directly in the root or a linked panel; move any wrapper's layout onto the route or inside it (docs/contract-for-agents.md, "Tabs and stacks")
```

### `lower-route-scroll`

```contract
routes nav:
  home "/"
component A:
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="list" position="absolute" inset=0:
          scroll id="feed" height=400:
            text e.url
```

```text
9:40 [lower-route-scroll] this route's `navigationScroll="list"` names no element: nothing in the route has `id="list"`, so no host finds its content scroller (on iOS the large title stays still and nothing scrolls under the bar). Give the route's scroller, a `scroll` or `list` right after its `header`, `id="list"`, or remove `navigationScroll` (docs/contract-for-agents.md, "Routes and web documents")
```

### `lower-route-field`

```contract
routes nav:
  tab home "/" render=static
component A:
  view:
    text "a"
```

```text
2:16 [lower-route-field] `render` is a word: client, build, cached or request (route `home`)
```

### `lower-share-picture`

```contract
component A:
  action go:
    share(files=["#card"])
  view:
    button press=go:
      text "a"
```

```text
3:18 [lower-share-picture] `files=["#card"]` names no element: nothing in the view has `id="card"`, so there is no element to draw. Give the element to share `id="card"`
```

### `lower-animation-name`

```contract
component A:
  view:
    text "a" animation="pulse 1s infinite"
```

```text
3:24 [lower-animation-name] `animation` names `pulse`, and no `keyframes pulse` is declared
```

### `lower-exit-endless`

```contract
keyframes leave:
  to opacity=0
component A:
  view:
    text "a" -exact-exit-animation="leave 1s infinite"
```

```text
5:36 [lower-exit-endless] an `-exact-exit-animation` must end: its node is removed when it does, so it cannot be `infinite` or `paused`
```

### `lower-timeline-row`

```contract
keyframes ring:
  to r=40
component A:
  view:
    box animation="ring 1s linear both" animation-timeline="--pull" animation-range="0px 100px"
```

```text
5:19 [lower-timeline-row] `keyframes ring` animates `r`, and this `animation` follows an `animation-timeline`: a timeline drives paint rows only (opacity, translate, scale, rotate, the colours, box-shadow), never layout or geometry (LLP 1057.003 Q1)
```

### `lower-timeline-endless`

```contract
keyframes fade:
  to opacity=0
component A:
  view:
    box animation="fade 1s infinite" animation-timeline="--pull" animation-range="0px 100px"
```

```text
5:19 [lower-timeline-endless] `fade` repeats forever, and this `animation` follows an `animation-timeline`: a timeline spans an animation's whole length, so it must end (LLP 1057.003)
```

### `lower-keyframe-property`

```contract
keyframes grow:
  from width=10
component A:
  view:
    text "a"
```

```text
2:8 [lower-keyframe-property] `width` cannot animate: keyframes take opacity, translate, scale, rotate, stroke-dashoffset, r, cx, cy, x, y, rx, ry, color, background-color, border-color and its sides, -exact-tint-color, box-shadow, fill, stroke, font-weight, font-stretch, font-variation-settings and animation-timing-function (LLP 1055.000 D6, D15; LLP 1062 D9; LLP 1019 §13 D10)
```

### `lower-reorder-collection`

```contract
component A:
  state moved = ""
  resource rows = rows() as shape string[]
  action drop(item: string, before: string?):
    moved = item
  view:
    list id="cities" reorderdrop=drop height=300:
      for city in rows key=city:
        row:
          box reorderFor="cities" width=24 height=24
          text city
```

```text
7:22 [lower-reorder-collection] `reorderdrop` reorders a virtualized list's rows, and every host drags only those: write `list virtualized=true` with one `for`, and give each row a handle with `reorderFor` naming the list's `id`; on a list that is not virtualized it would never fire
```

### `lower-media-session`

```contract
component A:
  state seek = 0
  action skip:
    seek = seek + 30
  view:
    audio "assets/a.mp3" seekforward=skip
```

```text
6:26 [lower-media-session] `seekforward=` belongs to a media session: give this `audio` a `metadata=`
```

### `lower-iframe-partition-sandbox`

```contract
component A:
  view:
    iframe "https://example.com" partition="persist:work" sandbox="allow-scripts"
```

```text
3:59 [lower-iframe-partition-sandbox] an `iframe` with a `partition` takes no `sandbox`: its guest is a top-level page, which WebKit cannot sandbox; drop one of the two
```

### `lower-iframe-partition-message`

```contract
component A:
  action got(data: string):
    let x = data
  view:
    iframe "https://example.com" partition="persist:work" message=got
```

```text
5:59 [lower-iframe-partition-message] an `iframe` with a `partition` has no `message`: a partitioned guest has no way to the app that a browser tab lacks
```

### `lower-iframe-partition-src`

```contract
component A:
  view:
    iframe "/deck/index.html" partition="persist:work"
```

```text
3:12 [lower-iframe-partition-src] an `iframe` with a `partition` shows web pages: "/deck/index.html" is not an http, https or about:blank URL (a bundled or `app:/` page is the app's own; frame it without `partition`)
```

### `lower-frame-command`

```contract
component A:
  action back:
    traverseHistory("tab", -1)
  view:
    iframe "https://example.com" id="page" partition="work"
    button "back" press=back
```

```text
3:21 [lower-frame-command] `traverseHistory("tab", …)` names no iframe: nothing in the view is an `iframe` with `id="tab"`
```

### `lower-frame-capture-path`

```contract
component A:
  action snap:
    captureScreenshot("tab", "/tmp/shot.png")
  view:
    column:
      iframe "https://example.com" id="tab"
      button "snap" press=snap
```

```text
3:30 [lower-frame-capture-path] `captureScreenshot` writes the app's own files: an `app:/data/…`, `app:/cache/…` or `app:/tmp/…` path, not "/tmp/shot.png"
```

### `lower-timer-wait`

```contract
component App:
  state count = 0
  action tick:
    count = count + 1
  task t mount:
    after(1, tick, wait=bogus)
  view:
    text "timer"
```

```text
6:20 [lower-timer-wait] Use one `wait=frame|update|scrollend|idle` with optional `max=1..4294967295` for scrollend or idle, or `tolerance=0..4294967295`. Values must be literal whole milliseconds; specify each option once
```

### `lower-table-content`

```contract
component App:
  view:
    table:
      td:
        text "a"
```

```text
4:7 [lower-table-content] `td` belongs in a `tr`
```

### `lower-dl-content`

```contract
component App:
  view:
    column:
      dd:
        text "a"
```

```text
4:7 [lower-dl-content] `dd` belongs in a `dl`
```

### `lower-resource-for-source`

```contract
type T = {
  epochAtZero: number,
}
component A:
  state zones = ["a"]
  resource time = exactTime() for z in zones as shape T
  view:
    text "a"
```

```text
6:3 [lower-resource-for-source] `exactTime` is the runner's, one answer for the app: a resource over a list asks a data source for each element
```

### `lower-resource-keep-identity`

```contract
type Note = {
  title: string,
}
source oneNote(id: string) -> Note:
  url "https://notes.example/notes/{id}"
component A:
  state draft = "1"
  resource note = oneNote(draft) as shape Note else empty() keep
  view:
    text "a"
```

```text
8:3 [lower-resource-keep-identity] `note` cannot say `keep`: its request reads the state `draft`, which is not the router. A kept answer is shown at the next launch only for the request that launch sends, which it computes before any answer lands
```

### `lower-resource-keep-secret`

```contract
type Note = {
  title: string,
}
source mine() -> Note[]:
  url "https://notes.example/mine"
  header "Authorization" "Bearer {secret:token}"
component A:
  resource notes = mine() as shape Note[] else empty() keep
  view:
    text "a"
```

```text
8:3 [lower-resource-keep-secret] `notes` cannot say `keep`: its request names the secret `token`. This slice keeps only answers any launch of this app may see; an answer fetched with a secret needs account keying (LLP 1172.009 step 3). Remove `keep`
```

## Imports and blocks

### `contract-no-imports`

```contract
use theme from "./theme.ts"
component A:
  view:
    text "a"
```

```text
1:1 [contract-no-imports] `use … from "./theme.ts"` is not admitted: only a `.contract` file may be used — data comes from the app's Rust data source and formatting from the stdlib roster (LLP 1004 D4)
```

### `contract-task-body`

```contract
component A:
  state n = 1
  action tick:
    n = n + 1
  task t mount:
    later(60, tick)
  view:
    text "a"
```

```text
6:10 [contract-task-body] a task body is `every(ms, action)`, `every(frame, action)`, `after(ms, action)` or `change(action)` with `key=`
```

### `contract-style-literal`

```contract
style Card:
  padding=16 gap=n
component A:
  view:
    text "a"
```

```text
2:14 [contract-style-literal] `gap` in `style Card` must be a literal: a style is constant, and a node's own attribute may compute
```

### `contract-use-unresolved`

This example passes source text to `contract::compile` without a file path. When you build a file, the compiler resolves the import relative to that file.

```contract
use Row from "./row.contract"
component A:
  view:
    text "a"
```

```text
1:1 [contract-use-unresolved] `use Row from "./row.contract"` needs this file's own path to resolve: compile it with `contract build <file>` (`compile_path`)
```

### `contract-sequence-body`

```contract
component A:
  state on = false
  action go:
    on = true
  sequence s when on:
    every(100, go)
  view:
    text "a"
```

```text
6:5 [contract-sequence-body] `every(…)` is not `play`: a sequence body is one `play(tracks, bpm=…)`: the tracks, then `bpm=` (or `clock=`), `from=`, `countIn=`, `clockOut=` and `ended=` by name
```

## First frame

`exact check` catches the unknown page field during compilation. The viewport, transport and MIDI examples pass that check and fail when `contract::bake` prepares the first frame.

### `bake-viewport-field`

```contract
type Viewport = {
  depth: number,
}
component A:
  resource viewport = exactViewport() as shape Viewport
  view:
    text `${viewport.depth}`
```

```text
[bake-viewport-field] `viewport` declares `depth`, which exactViewport does not answer; it answers width, height, devicePixelRatio, safeAreaTop, safeAreaRight, safeAreaBottom, safeAreaLeft, segments, keyboardHeight, screenReader, prefersReducedMotion, prefersReducedTransparency, prefersContrast, prefersColorScheme, colorGamut, dynamicRange, displayMode, arrangementAvailable, devicePosture, horizontalViewportSegments, verticalViewportSegments, pointer, hover, gpuTier, accessibilityTextSize, update
```

### `bake-page-field`

```contract
type Page = {
  focused: bool,
}
component A:
  resource page = exactPage() as shape Page
  view:
    text (page.focused ? "yes" : "no")
```

```text
5:3 [bake-page-field] exactPage() has no field `focused`. Choose from platform, visibilityState, frozen, onLine, canShare, canShareFiles, canSharePictures, canOpenFiles, hasFocus, navigationType, persisted, restores, iframePartition, name.
```

### `bake-transport-field`

```contract
type T = {
  state: string,
  beat: number,
}
component A:
  resource t = exactTransport() as shape T
  view:
    text t.state
```

```text
[bake-transport-field] `t` declares `beat`, which exactTransport does not answer; it answers state, reason, bpm, anchorAt, anchorBeat, clock
```

### `bake-midi-field`

```contract
type Port = {
  id: string,
  channel: number,
}
type M = {
  state: string,
  outputs: Port[],
}
component A:
  resource m = exactMIDI() as shape M
  view:
    text m.state
```

```text
[bake-midi-field] `Port` declares `channel`, which a MIDI port does not answer; it answers id, name, manufacturer, state
```
