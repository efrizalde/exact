# Contract: a guide for humans

Contract is the language you write an Exact app's screens in. A `.contract` file declares the data an app shows, the state it keeps, the actions that change that state, and the view each host draws. The compiler checks the whole file before anything runs, and each host, such as the web, iOS or Android, draws the view with its own controls.

This guide teaches the current syntax, Contract Slate v1, one topic at a time. Each chapter's examples compile with the compiler on `main`. [Your first component](#your-first-component) shows how to compile a file, and how to find which hosts run it.

- [Your first component](#your-first-component): a counter, and how to run it.
- [Files, indentation and literals](#files-indentation-and-literals): blocks, comments, imports and literal values.
- [Values and types](#values-and-types): records, enums, options and lists.
- [Expressions and functions](#expressions-and-functions): operators, `match`, `fn` and list methods.
- [State, derives and actions](#state-derives-and-actions): what an action reads and writes, and the limits on one evaluation.
- [Views and repeated content](#views-and-repeated-content): elements, conditions, loops, styles and events.
- [Components, providers and slots](#components-providers-and-slots): props, `provide` and `inject`, and `slot`.
- [Routes and overlays](#routes-and-overlays): screens, Back, redirects, sheets, alerts and menus.
- [Resources and mutations](#resources-and-mutations): HTTP sources, replies, build-time data and collections.
- [Time and localization](#time-and-localization): timers, the date and translated text.

The archived Exact 2 guide uses an older syntax, which the compiler refuses. For example, it refuses top-level `shape` declarations (`syntax-legacy-shape`, use `type` instead) and `and` (`syntax-legacy-boolean-op`, use `&&`).

## Your first component

A component describes what to display and how to react to input. In the [counter example](https://github.com/expo/exact/tree/main/apps/web-fixture/counter), each press adds one to the value on screen.

Open `apps/web-fixture/counter/counter.contract`.

```contract
component Counter:
  state count = 0
  action increment:
    count = count + 1
  view:
    column:
      text `${count}` testId="counter-value"
      button press=increment testId="counter-increment":
        text "Add one fold"
```

- `state` stores a number for this instance of the component.
- `action` describes the change. The button calls `increment` on each press.
- `view` displays the current number above the button. The two test IDs give the controls stable names for a driver.

### Try it

After [building the CLI](start.md), run these commands from the checkout.

```sh
mkdir -p target/site
target/debug/exact --static-web build apps/web-fixture/counter --out target/site/counter --json > target/site/counter.json
bun web/serve/serve.mjs --publication target/site/counter
```

Open the server URL with `/counter` at the end. Press **Add one fold** twice. The counter should now show **2**. The root URL shows a static page. Compare the two routes in [app.contract](https://github.com/expo/exact/blob/main/apps/web-fixture/counter/app.contract).

### Check a file without a host

`contract build` compiles a file and prints its diagnostics. From the root of the checkout, build the compiler and check the counter.

```sh
cargo build --locked -p contract
target/debug/contract build apps/web-fixture/counter/counter.contract --json
```

An empty array (`[]`) means that the file compiles with no errors and no warnings. Each diagnostic has an `id` and a message naming the rule and fix; [the diagnostics reference](../../@main/diag/REFERENCE.md) and `exact explain <id>` cover CLI diagnostics and selected compiler diagnostics (such as `analyze-read-after-assign` and `lower-termination-bound`). `contract vocab <name>` prints the compiler's own notes on a tag, an attribute, a function or a concept, such as `contract vocab modal` (some cards still show the colon-less form).

### Check which hosts run a file

`exact check <host> app.contract` checks a file for `web`, `ios`, `android`, `macos` or `linux`. To check the counter and its imports for the web, run this command from the root of the checkout.

```sh
target/debug/exact check web apps/web-fixture/counter/app.contract
```

The web check also reads the folder's `app.json` manifest (see [Files, indentation and literals](#files-indentation-and-literals)). A file can compile and still use something a host refuses. Check each host you ship to.

- The web build refuses some expressions that read state, including the [record update](#records) and the call to `floor` in the [price function](#functions) (`web.static-required`).
- iOS refuses a plain checkbox (`input(type="checkbox", ...)`), while accepting a switch (`input(type="checkbox", switch, ...)`) or `button(role="checkbox", aria-checked=...)`.
- No host runs translated text yet (see [Translated text](#translated-text)).

## Files, indentation and literals

An app is a folder with an `app.json` manifest and an `app.contract` entry file. The first `component` in `app.contract` is the root of the app. Other files hold more declarations, and the entry file imports them with `use`. A minimal `app.json` for checking or building an app looks like this:

```json app.json
{
  "name": "Demo",
  "app": {
    "id": "dev.exact.demo",
    "name": "Demo"
  }
}
```

### Blocks and indentation

A line that ends with `:` opens a block. The lines of the block are indented two spaces more than its header. A component, its `view`, an `action`, an `if`, a `for` and an element with children are all blocks.

```contract
component Greeting:
  state name = "World"
  view:
    column(gap=8, padding=16):
      text("Hello")
      text(name, font-weight=700)
```

- Indent with spaces. A tab is refused (`syntax-tab-indent`).
- Inside `( )`, `[ ]` and `{ }`, indentation does not matter, so a long attribute list, record or `match` can span multiple lines.
- A line that ends with `+`, `-`, `*`, `/`, `&&`, `||`, `??`, `==`, `!=`, `<=` or `>=` continues on the next line.
- `exact fmt --canonical app.contract` rewrites a file in the canonical spelling: two-space indentation and a `:` after every block header.

### Comments and discarded lines

`//` starts a comment that runs to the end of the line. `/-` discards the declaration, attribute or view subtree that follows it, so you can turn off part of a view without deleting it.

```contract
// The app's root component.
component App:
  view:
    column(gap=8):
      text("Shown")
      /- text("Not shown while you work on it")
```

### Elements and attributes

An element is a tag, its content and its attributes. Contract accepts two spellings, and the formatter keeps the one you write:

- With parentheses: `text("Hello", font-size=20)`. Inside the parentheses, a comma separates the items.
- With spaces: `text "Hello" font-size=20`.

The first item without a name is the element's content: the text of a `text` or a `button`, or the source of an `image`. The other items are attributes, written `name=value`. A value can be any expression, such as `12`, `name`, `pending(items)` or `(dense ? 4 : 12)`. The parentheses are optional, but they show where a longer value ends.

### Literals

| Literal | Examples |
| --- | --- |
| Number | `12`, `1.5`, `-40` |
| Length or duration | `14px`, `1.5rem`, `100%`, `300ms`, `2s`, `45deg` |
| String | `"Hello"` |
| Template string | `` `${count} items` `` |
| Boolean | `true`, `false` |
| No value | `none` |
| List | `["a", "b"]`, `[]` |

A template string puts the value of each `${...}` expression into the text.

### Imports

A file can use only the names it declares and the names it imports. `use` names each import and the file it comes from.

```contract parts.contract
type Station = {
  name: string,
  minutes: number,
}

component StationRow(station: Station):
  view:
    row(gap=8):
      text(station.name)
      text(`${station.minutes} min`)
```

```contract
use { Station, StationRow } from "./parts.contract"

component App:
  state stations = [
    Station(name="Palo Alto", minutes=4),
    Station(name="Menlo Park", minutes=9),
  ]
  view:
    column(gap=12, padding=16):
      for s in stations key=s.name:
        StationRow(station=s)
```

`use A, B from "./file.contract"` is the same import without braces. Import every name the file uses: a file that builds a `Station` without importing it is refused (`contract-use-missing`). `target/debug/contract fmt --uses app.contract` (on the `contract` binary) writes the missing names into the `use` line.

## Values and types

The basic types are `number`, `string` and `bool`. A number is a 64-bit floating-point value, as in JavaScript. Records, enums, options and lists are built from these types.

### Records

`type` declares a record and its fields. Build a record by calling its type with a value for each field by name. `with { ... }` copies a record and replaces the named fields.

```contract
type Ticket = {
  id: string,
  title: string,
  points: number,
  done: bool,
}

component App:
  state ticket = Ticket(id="t1", title="Fix login", points=3, done=false)
  derive closed = ticket with { done: true }
  derive changed = closed != ticket
  view:
    column(gap=8):
      text(ticket.title)
      text(changed ? "Closing changes it" : "Already closed")
```

Two records are equal when every field is equal. A trailing comma after the last field is optional. For this example, `exact check web` refuses the field read and record update (`web.static-required`).

### Enums

`enum` declares a value that is one of a fixed set of cases. A case can carry values. Write a case as `Name.Case`, and pass the values of a case in order.

```contract
enum Filter = All | Open | Done

enum Draft = Clean | Editing(text: string)

component App:
  state filter = Filter.Open
  state draft = Draft.Clean
  action edit(text: string):
    draft = Draft.Editing(text)
  action show(f: Filter):
    filter = f
  view:
    column(gap=8):
      match draft:
        Clean:
          text("Saved")
        Editing(text):
          text(text)
      input(input=edit, aria-label="Note")
      button("Show done", press=show(Filter.Done))
```

`match` reads the case and the values it carries. [Expressions and functions](#expressions-and-functions) shows `match` as an expression.

### Options

`T?` is a value of type `T` or no value. `none` is no value, and `some(x)` is the value `x`. Read an option with `??`, which gives a fallback for `none`, or with `match`.

```contract
type Person = {
  name: string,
  nickname: string?,
}

component App:
  state person = Person(name="Guest", nickname=none)
  derive called = person.nickname ?? person.name
  action nick(text: string):
    person = person with { nickname: some(text) }
  view:
    column(gap=8):
      text(`Hello, ${called}`)
      input(input=nick, aria-label="Nickname")
```

`x?.f` reads the field `f` of an optional record and gives an option, so `items.find(i => i.done)?.title ?? "None"` reads a title when a done item exists. The field that `?.` reads must not be an option itself: read an optional field of an optional record with `match`.

### Lists

`T[]` is a list of `T`. `T[N]` is a list of at most `N` items, which the compiler uses to bound the work on that list (see [evaluation limits](#evaluation-limits)). Contract has no `xs[i]`: `xs.at(i)` gives an option, and `xs.at(-1)` is the last item. A list is a value, so a method returns a new list and never changes the list it reads.

## Expressions and functions

### Operators

| Kind | Operators |
| --- | --- |
| Arithmetic | `+`, `-`, `*`, `/`, `%`, unary `-` |
| Comparison | `==`, `!=`, `<`, `<=`, `>`, `>=` |
| Logic | `&&`, `\|\|`, `!` |
| Choice | `cond ? a : b` |
| Option | `x ?? fallback`, `x?.field` |
| Resource or mutation status | `x is Ok`, `x is Pending`, `x is Failed`, `x is Idle` |

`+` also joins strings. Strings compare in UTF-16 code-unit order, as on the web.

### match

`match` chooses by the case of an enum or an option, or by the state of a resource. As a statement or a view node, each case is a block. As an expression, cases can be written in braces (`match s { case Small => "S", ... }`) or as an indented block (`match s:`).

```contract
enum Size = Small | Medium | Large

fn label(s: Size) -> string = match s {
  case Small => "S",
  case Medium => "M",
  case Large => "L",
}

component App:
  state size = Size.Medium
  view:
    text(label(size))
```

On the web, `exact check web` currently refuses this example because `size` holds a non-scalar state value (`web.static-required`).

### Functions

`fn` declares a pure function at the top of a file: its parameters and its result have types, and it reads nothing else. A one-line body follows `=`. A longer body is a block of `let` lines with the result on its last line.

```contract
fn price(cents: number) -> string:
  let dollars = floor(cents / 100)
  let rest = cents % 100
  `$${dollars}.${rest < 10 ? "0" : ""}${rest}`

fn twice(n: number) -> number = n * 2

component App:
  state cents = 1250
  view:
    column:
      text(price(cents))
      text(price(twice(cents)))
```

For this example, `exact check web` refuses the call to `floor` inside `price` (`web.static-required`).

### Lists and strings

Lists and strings have a `length` property (`xs.length`) and methods with the web's names: `map`, `filter`, `find`, `some`, `every`, `concat`, `slice`, `join`, `includes`, `indexOf`, `at`, `isEmpty`, `toLowerCase`, `toUpperCase`, `startsWith`, `endsWith`, `trim`, `split` and `replaceAll`. A callback is written `x => expr`.

```contract
type Item = {
  name: string,
  cents: number,
}

component App:
  state items: Item[64] = [
    Item(name="Milk", cents=349),
    Item(name="Bread", cents=1200),
  ]
  state query = ""
  derive shown = items.filter(i => i.name.toLowerCase().includes(query.toLowerCase()))
  derive cheap = items.some(i => i.cents < 500)
  derive names = items.map(i => i.name).join(", ")
  action search(text: string):
    query = text
  view:
    column(gap=8):
      input(value=query, input=search, aria-label="Search")
      for i in shown key=i.name:
        text(i.name)
      text(names)
      text(cheap ? "Something is under $5" : "Nothing is under $5")
```

Contract has no `sort`, `reduce`, `pow` or `parseInt`. `sortBy(xs, x => key)` sorts by a key, and `contract vocab <name>` tells you what to use for a name that Contract does not have. `contract vocab --all` lists every function.

## State, derives and actions

A component's data has three kinds of name:

- `state` is a value that the component keeps and that actions change.
- `derive` is a value computed from other values. It changes when they change, and nothing can assign it (`type-assign-not-state`).
- An `action` changes state. A press, a key, a timer or a reply calls it.

### Actions read the state before the action

Every read in an action sees the state as it was when the action started, and every write takes effect when the action ends. So the compiler refuses a read of a state after the action writes it (`analyze-read-after-assign`). Use `let` to keep a value that later lines read.

```contract
component App:
  state count = 0
  state history: number[32] = []
  action add(n: number):
    if n <= 0:
      count = 0
    elif n > 100:
      count = 100
    else:
      let next = count + n
      count = next
      history = history.concat([next]).slice(-31)
  action reset:
    add(0)
  view:
    column(gap=8):
      text(`${count}`)
      button("Add one", press=add(1))
      button("Reset", press=reset)
```

- `let` names a value. It cannot be assigned again (`type-let-reassign`), and each branch of an `if` has its own `let` names.
- An action can call another action, as `reset` calls `add`. No action can call itself, directly or through others (`syntax-call-cycle`).
- `if`, `elif`, `else` and `match` choose which statements run.

### Keep a setting across launches

Add `persist` to a state to keep its value across launches on [hosts that save settings](data.md#save-a-small-value). Only the root component's state can persist (`type-persist-child`). Use a number, a string, a bool, or an option or list of these (`type-persist-type`). For records, see [Resources and mutations](#resources-and-mutations).

```contract
component App:
  state units = "C" persist
  action use(u: string):
    units = u
  view:
    row(gap=8):
      button("Celsius", press=use("C"))
      button("Fahrenheit", press=use("F"))
      text(`Showing °${units}`)
```

### Evaluation limits

One evaluation, such as one action or the update of one derive, may take at most 65,536 list steps. The compiler warns (`lower-termination-bound`) when it cannot prove that a derive or an action stays within that limit, for example when a state list has no maximum length. Give the state a bounded type, as in `state items: Item[256] = []`, or limit the list with `slice` before you iterate over it. At run time, a derive that reads another derive nests one level, and the nesting stops at 64 levels.

## Views and repeated content

The root component's `view` holds exactly one element (`lower-one-root`). Put more than one element in a `column` (top to bottom) or a `row` (side by side).

### Conditions and loops

- `if`, `elif` and `else` show one branch.
- `for x in xs key=k` repeats its block for each item. The key names each item, so a row keeps its own state when the list changes order. An `empty:` block after the loop shows when the list has no items.
- `let` in a view names a value for the lines after it in the same block.
- `match` shows the block for one case.

```contract
type Task = {
  id: string,
  title: string,
  done: bool,
}

component App:
  state tasks: Task[64] = [
    Task(id="a", title="Write tests", done=false),
    Task(id="b", title="Ship", done=true),
  ]
  action toggle(id: string, done: bool):
    tasks = tasks.map(t => t.id == id ? t with { done: done } : t)
  view:
    column(gap=12, padding=16):
      let open = tasks.filter(t => !t.done)
      text("Tasks", role="heading", aria-level=1)
      if open.length == 0:
        text("All done")
      elif open.length == 1:
        text("One task left")
      else:
        text(`${open.length} tasks left`)
      for t in tasks key=t.id:
        row(gap=8):
          input(type="checkbox", checked=t.done, change=toggle(t.id), aria-label=t.title)
          text(t.title)
      empty:
        text("No tasks yet")
```

On iOS, `exact check ios` refuses a plain checkbox (`input(type="checkbox", ...)`); use a switch (`input(type="checkbox", switch, ...)`) or `button(role="checkbox", aria-checked=...)` when shipping to iOS.

### Events

An event attribute names the action to call: `press=save` on a button, `input=edit` on a field. The values you write in the call come first, and the event's own value comes after them. In the example above, `change=toggle(t.id)` calls `toggle` with the task's ID and then the checkbox's new `checked` value, so `toggle` takes `(id: string, done: bool)`. A text field gives a `string`, a checkbox or a switch a `bool`, a range input a `number`, and `press` and `submit` give nothing. When the parameters do not match, the compiler says which ones the event passes (`analyze-handler-arity`).

[Interactions across hosts](interactions.md) lists the controls each host draws and the events it sends.

### Styles

An element takes its style properties as attributes with CSS names, such as `padding=12` or `font-weight=700`. `style` declares a named set of properties at the top of a file, and `style=[...]` applies one or more of them. A property written on the element replaces the same property from a style.

```contract
style Card:
  padding=12
  border-radius=8
  background-color="-exact-secondary-background"

style Faded = Card with:
  opacity=0.6

style tone(urgent: bool):
  color=(urgent ? "-exact-system-red" : "-exact-label")

component App:
  state urgent = true
  view:
    column(gap=8, padding=16):
      column(style=[Card]):
        text("Due today", style=[tone(urgent)])
      column(style=[Faded]):
        text("Done yesterday")
```

- `style B = A with:` starts from `A` and adds or replaces properties.
- A style with parameters, such as `tone(urgent: bool)`, computes its values.
- `-exact-label`, `-exact-secondary-background` and `-exact-system-red` are color roles: each host draws its own color for the role, in light and dark mode. A fixed hex color stays the same in dark mode, so the compiler warns about it (`lower-colour-one-scheme`).

[Elements and styles](../../@main/web/ELEMENTS-AND-STYLES.md) lists the tags, attributes and styles that the web compiler accepts.

### Long lists

`list virtualized=true` creates rows in and around the visible area. Limit its height with `height`, `max-height` or `flex` (`lower-collection-unbounded`). It holds exactly one `for` and nothing beside it (`lower-collection-template`), so a header or a loading row is an item of the list. `estimated-item-height` tells the list how tall a row is before it is drawn.

Start with one page of rows so there is a last row to scroll to. Here `range(24)` gives the numbers 0 through 23. As you scroll near the end, `reachend=more` calls `more` to append the next 24 numbers, up to 1,000 rows.

```contract
component App:
  state rows: number[1000] = range(24)
  action more:
    rows = rows.concat(range(24).map(i => rows.length + i)).slice(0, 1000)
  view:
    list(virtualized=true, height=400, estimated-item-height=48, reachend=more):
      for r in rows key=r:
        row(height=48):
          text(`Row ${r}`)
```

## Components, providers and slots

A component that another component uses is a child component. Its parameters (props) follow its name, and each use passes them by name. A parameter can have a default value. A parameter of type `action(T)` lets the child call an action of its parent.

```contract
type Contact = {
  id: string,
  name: string,
  starred: bool,
}

component App:
  state contacts: Contact[64] = [
    Contact(id="1", name="Home", starred=false),
    Contact(id="2", name="Work", starred=true),
  ]
  action star(id: string):
    contacts = contacts.map(c => c.id == id ? c with { starred: !c.starred } : c)
  view:
    column(gap=8, padding=16):
      for c in contacts key=c.id:
        ContactRow(contact=c, toggle=star)

component ContactRow(contact: Contact, toggle: action(string), compact: bool = false):
  state expanded = false
  action flip:
    expanded = !expanded
  view:
    column(gap=4):
      row(gap=8):
        text(contact.name)
        button(contact.starred ? "Unstar" : "Star", press=toggle(contact.id))
        button(expanded ? "Less" : "More", press=flip)
      if expanded && !compact:
        text(`ID ${contact.id}`)
```

- A `props:` block inside the component is the other spelling of the same parameters.
- A child can have its own `state`, `derive` and `action`. Under a `for`, each row has its own copy, which stays with the row's key when the list changes order and goes away with the row.

### provide and inject

`provide` makes a value available to every component in the providing component's view, without a prop at each use. A component reads it with `inject` and its type. The nearest providing component wins.

```contract
component App:
  state dense = true
  provide:
    dense
  view:
    column:
      Label(text="First")
      Label(text="Second")

component Label(text: string):
  inject:
    dense: bool
  view:
    text(text, padding=(dense ? 4 : 12))
```

A bare name, as `dense` here, provides the value of that name. `name = expr` provides a computed value, and an action can be provided too.

### Slots

A component that says `slot` takes the elements indented under its use, and shows them where its view says `children`. A layout is written once, and each screen fills it.

```contract
component App:
  view:
    column(gap=16):
      Section(title="Today"):
        text("Two meetings")
      Section(title="Tomorrow"):
        text("Nothing planned")

component Section(title: string):
  slot
  view:
    column(gap=8):
      text(title, font-weight=700)
      children
```

## Routes and overlays

A screen that a person moves to is a route. `routes` gives each screen a name and a path, and the router value it declares (`nav` here) is the app's navigation state. Routes give the web its Back button and a URL for each screen, iOS its navigation bar, Back button and edge swipe, macOS its toolbar Back navigation, and Android predictive Back.

```contract
routes nav:
  recipes "/" Recipes:
    recipe "/recipes/:name" Recipe
  redirect "/r/:name" -> recipe status = 301
  notfound render=build

component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main(navigationKey=`${top(nav).id}`, navigate=follow, width="100%", height="100%"):
      outlet

component Recipes:
  action open(name: string):
    nav = push(nav, path("recipe", name))
  view:
    column(gap=8, padding=16):
      text("Recipes", role="heading", aria-level=1)
      for n in ["Pancakes", "Ramen"] key=n:
        button(n, press=open(n))

component Recipe(name: string):
  view:
    column(padding=16):
      text(name, role="heading", aria-level=2)
```

- A route line is a name, a path and the component that draws it. A route indented under another is pushed on top of it. `:name` in a path is a parameter, which the route's component takes as a prop of the same name.
- `outlet` in the root's view draws the current stack of screens.
- `redirect "/old" -> route` sends an old path to a route. It is a `302` unless it says `status = 301`.
- `notfound` is the screen for a path that no route matches (`notfound render=build MyNotFound` uses a custom component; without `notfound`, the compiler adds a "Page not found" screen). On the web, a `notfound` line needs `render=build`.
- `render=build` on a route prerenders it as a static HTML page on the web (see [Resources and mutations](#resources-and-mutations) for `pages=`).

### Move between screens

A router is a value. An action moves to another screen by assigning a new router to `nav`.

| Function | Result |
| --- | --- |
| `push(nav, location)` | Adds a screen unless its URL is already on top. |
| `back(nav)` | Removes the top screen if there is a screen below it. |
| `replace(nav, location)` | Changes the top screen and keeps its ID. At the root, the location must match the root route. |
| `reset(nav, location)` | Replaces the whole stack with the screens that lead to `location`. |
| `go(nav, location)` | Goes to an open screen, or else pushes one. Use it for links and `navigate`. |
| `open(nav, location)` | Opens `location` in the tab that declares its route. |
| `select(nav, tab)` | Shows a tab. |

`path("recipe", name)` builds a location from a route's name and its parameters. To read the current screen, use `top(nav)` (its `name`, `url`, `id` and `params`), `stack(nav)`, `depth(nav)`, `searchParam(entry, "q")` for a query value, and `fragment(entry)` for the text after `#`. `tab name "/path"` lines declare tabs, each with its own stack of screens. Run `contract vocab screen` and `contract vocab tabs` for the layouts that the hosts expect.

### Sheets, alerts and menus

- A form over the screen, with Save and Cancel, is a route with `navigationPresentation="modal"`. It opens as a native sheet on iOS, macOS and Android, and as a modal overlay on the web where Escape closes it and the screen behind it is inert. Run `contract vocab modal` for a complete sheet.
- A question with buttons is a `dialog role="alertdialog"`. Open it with `showModal(id)` in an action, or with `commandfor="id"` and `command="show-modal"` on a button. A button with `commandfor="id"` and `command="close"` closes it.
- A menu is a `column popover="auto" role="menu"` of buttons, which a button opens with `popovertarget`. Run `contract vocab menu` for menus and long-press menus.

```contract
component App:
  state items: string[16] = ["Milk", "Eggs"]
  state aimed = ""
  action ask(item: string):
    aimed = item
    showModal("remove")
  action remove:
    items = items.filter(i => i != aimed)
  view:
    column(gap=8, padding=16):
      for i in items key=i:
        button(`Delete ${i}`, press=ask(i), destructive=true)
      dialog#remove(role="alertdialog", aria-label=`Delete ${aimed}?`):
        text("This can’t be undone.")
        button("Delete", press=remove, destructive=true, commandfor="remove", command="close")
        button("Cancel", commandfor="remove", command="close")
```

`tag#id` gives an element an `id`, so `dialog#remove` is `dialog(id="remove", ...)`. `destructive=true` marks a button that deletes something.

## Resources and mutations

An app reads data with a `resource` and writes data with a `mutation`. Both call a source. You can declare a source in Contract, as here, or [export a function from `app.ts`](typescript.md). For browser requests, see [Data on the web](../../@main/web/DATA.md).

### Declare HTTP sources

`source name(params) -> Type:` declares one HTTP request. `api` groups sources that share a base URL and other lines. Inside an `api`, `get`, `post`, `put`, `patch` and `delete` with a quoted path add that path to the base URL and set the method.

```contract
type Item = {
  id: string,
  name: string,
}

type Reply = {
  ok: bool,
}

api store:
  url "https://api.example.com"
  source items() -> Item[]:
    get "/items"
    pointer "/data"
  source add(name: string) -> Reply:
    post "/items"
    body json

component App:
  state name = ""
  resource items = store.items()
  mutation added as shape Reply refreshes items
  action edit(v: string):
    name = v
  action save:
    if !(added is Pending):
      send added = store.add(name)
  view:
    column(gap=8):
      input(value=name, input=edit, aria-label="Name")
      button("Add", press=save, disabled=pending(added))
      match items:
        Ok(xs):
          for i in xs key=i.id:
            text(i.name)
        Pending:
          text("Loading…")
        Failed(e):
          text(e.message)
```

- A source's lines are `url` (with `{param}` for an argument), `method`, `header "Name" "value"`, `body json` (the parameters as one JSON object), `graphql "..."`, and `pointer "/data"` (a JSON Pointer to the part of the answer to read). The answer is read field by field, and the fields that the type does not name are ignored.
- The origin of an absolute URL is the source's grant. A source declared in Contract needs no `app.ts`.
- `contract vocab source` lists every line a source takes.

### Read a resource

`resource name = source(args)` asks the source when the app starts and again when an argument changes. Add `when cond` (for example `resource detail = store.item(id) when id != ""`) to skip asking while the condition is false. A `resource` calling a declared `source` or a built-in host source (`exactTime()`, `exactAccount()`) infers its type; an external source (such as one from `app.ts`) needs `as shape Type`.

`match` on a resource has four cases: `Ok(value)` for an answer, `Pending` while it is in flight, `Failed(e)` when it failed, and `Idle` for a resource whose `when` condition is false. A resource with no `when` is never `Idle`, so the compiler refuses that case for it (`type-match-unreachable`). Reading a resource directly without `match` (as in [The date](#the-date)) reads its current value, or the type's empty default until an answer arrives (`else empty()` sets an explicit placeholder).

`Failed(e)` and `failure(items)` give a `Failure` record with `code`, `message` and `reason` strings (`failure(items)` returns `Failure?`). `pending(items)` and `failed(items)` read the same states as booleans, and `current(items)` is true when the answer is for the current arguments. `refresh items` in an action asks again.

### Send a mutation

`mutation name as shape Type` holds the reply of a write (the `as shape Type` clause is required on mutations even though top-level record types use `type` instead of `shape`). An action sends it with `send name = source(args)`.

- `refreshes items` asks the named resources again after a reply.
- `then act` calls an action when the write succeeds.
- By default, a second `send` replaces the request that is in flight, and one path through an action can send that mutation only once (`analyze-send-twice`). `mutation saved as shape Reply queue` sends requests one at a time in order, and `mutation saved as shape Reply parallel` runs sends together without cancelling earlier ones; both are exempt from `analyze-send-twice`, and `parallel` cannot use `then` (`type-parallel-then`, use `refreshes` or `queue` instead).
- `added is Pending` is true while the request is in flight, which stops a second press from sending again.

### Data from a file at build time

`data name: Type from "./file.json"` reads a `.json`, `.md` or `.txt` file in the app's folder when the app compiles. A `.json` file is checked against `Type`, while `.md` and `.txt` files must have type `string`. Together with `render=build` and `pages=`, it prerenders one static page for each item.

```json articles.json
[
  { "slug": "intro", "title": "Introduction" },
  { "slug": "guide", "title": "Guide" }
]
```

```contract
type Article = {
  slug: string,
  title: string,
}

data articles: Article[] from "./articles.json"

routes nav:
  home "/" render=build HomePage
  article "/articles/:slug" render=build pages=articles.map(a => a.slug) ArticlePage
  notfound render=build

component App:
  view:
    column:
      outlet

component HomePage:
  view:
    main:
      for a in articles key=a.slug:
        link(href=path("article", a.slug)):
          text(a.title)

component ArticlePage(slug: string):
  derive article = articles.find(a => a.slug == slug)
  view:
    match article:
      some(a):
        h1(a.title)
      none:
        text("No such article")
```

`exact --static-web build` writes one HTML page for each slug that `pages=` gives. A slug that `pages=` does not give shows the `notfound` page.

### Collections

`collection notes: Note key id origin:` declares a set of records that the app keeps, keyed by `id`. A collection can also be backed by a source with `from source()`.

- In an action, change records with `write notes.add(...)`, `write notes.put(...)`, `write notes.set(key, ...)` or `write notes.remove(key)`. Use `write result = notes.add(...)` to inspect `pending(result)`, `failed(result)` and `failure(result)`.
- Read the rows in one `list virtualized=true` with literal `height` and `estimated-item-height`. Write `for row in notes:` without `key=` because the collection already declares its key (`type-collection-window`).

To [keep each account's notes separate](sign-in.md#keep-records-per-account), add `partition account keep-sealed` to the collection, declare `resource account = exactAccount()` in the root component and configure `auth` in `app.json` as in the [Notes example](../../@main/apps/notes/README.md).

Both forms pass `exact check` without a host. The host checks differ.

| `origin` collection | Accepted by `exact check` | Refused by `exact check` |
| --- | --- | --- |
| Unpartitioned | `macos`, `linux` | `web`, `ios`, `android` |
| Partitioned by account | `ios`, `linux` | `web`, `macos`, `android` |

## Time and localization

### Timers

A `task` is the only timer, and only the root component (the first component in `app.contract`) may declare one (`type-child-resource`). `every(ms, action)` calls the action again and again, and `after(ms, action)` calls it once. A task that says `mount` starts when the app launches. `when cond` runs the task only while the condition is true, so you start and stop it with a state.

```contract
component App:
  state now = 0
  state saved = false
  task tick mount:
    every(1000, step)
  task hide when saved:
    after(2000, clear)
  action step:
    now = performanceNow()
  action save:
    saved = true
  action clear:
    saved = false
  view:
    column(gap=8):
      text(`Seconds since launch: ${floor(now / 1000)}`)
      button("Save", press=save)
      if saved:
        text("Saved", role="status")
```

`performanceNow()` is the time in milliseconds since the app started, so a timer stores it in state, and a derive that reads that state updates on each tick. Run `contract vocab timers` for timer options such as `wait=idle`.

### The date

`exactTime()` is a built-in host fact filled at launch: `epochAtZero` is the time of the launch in milliseconds since 1970, and `utcOffset` is the offset of the person's time zone in minutes. Because it is built in and synchronous, `resource time = exactTime()` infers its type without `as shape`, and you can read `time.epochAtZero` and `time.utcOffset` directly without `match`. The current time is `epochAtZero + performanceNow()`.

```contract
component App:
  state now = 0
  resource time = exactTime()
  derive shown = time.epochAtZero + now
  task tick mount:
    every(60000, step)
  action step:
    now = performanceNow()
  view:
    column(gap=4):
      text(formatDate(shown, time.utcOffset, "medium"))
      text(formatDay(shown, shown, time.utcOffset, "day"))
      text(formatDate(shown, time.utcOffset, "iso"))
```

The middle line shows “Today” because `formatDay` compares `shown` with itself. The last line gives the same date as an ISO day key.

| Function | Result |
| --- | --- |
| `formatDate(ms, offset, style)` | The date. Styles: `"medium"`, `"month-year"`, `"month-day"` and `"iso"` (`2026-03-14`, a key for the day). |
| `formatDay(then, now, offset, style)` | "Today", "Yesterday", "Tomorrow" or the date. Styles: `"day"`, `"day-time"`, `"list"` and `"section"`. |
| `formatTime(ms, offset, style)` | The time of day. Styles: `"short"` and `"2-digit"`. |
| `formatNumber(n, style, ...)` | `formatNumber(n, "decimal", 1)`, `formatNumber(n, "percent")`, `formatNumber(n, "compact")` or `formatNumber(n, "currency", "USD")`. |

### Translated text

The compiler checks translated text, but no host runs it yet: `exact check` refuses `t` and `setLocale` for every host.

Put a table of strings for each language in `strings/<locale>.json` next to `app.contract`. Each table is a flat object of keys and texts, and `{name}` in a text is a placeholder. `t("key", name=value)` shows the text for the app's locale.

```json strings/en.json
{
  "greeting": "Hello, {name}",
  "switch": "Deutsch"
}
```

```json strings/de.json
{
  "greeting": "Hallo, {name}"
}
```

```contract
component App:
  state name = "Guest"
  action german:
    setLocale("de")
  view:
    column(gap=8):
      text(t("greeting", name=name))
      button(t("switch"), press=german)
```

- The base table is `en`, unless `app.json` names another with `"strings": { "base": "de" }`. A key missing from another table shows the base text.
- The compiler checks every `t` call against the base table, and refuses a key or a placeholder in another table that the base table does not have (`strings-unknown-key`, `strings-placeholder`).
- `setLocale("de")` switches the language, and `setLocale("")` goes back to the host's language.
