<!--
`contract vocab <name>` answers each concept below with its whole idiom (LLP 1116.004 D5.1):
what a builder looked up a recipe or the grammar for, answered in one lookup. A section is
`## <name>: <what it does>`, then `names: …`, the other names it answers to, then the answer:
a sentence or two, the minimal complete code, and the recipe for depth. A name that is also a
tag, attribute or function prints its entry first, then the concept. Every `contract` block
compiles (`contract/cli/tests/it/vocab.rs`).
-->

## scroll: scrolling to the top, or to an item
names: scrollTo, scrollToTop, scroll-to-top, scrollToIndex, scrollIntoView, scrollTop, scrollToEnd, scrollToBottom, scroll-to-bottom

From an action, `scrollIntoView(id)` scrolls every scroller above the element with that `id`
until it shows, as the web's `Element.scrollIntoView()` does: `block="start"` by default
(`"center"`, `"end"`, `"nearest"`), `behavior="smooth"` to animate. The top is the first
element's `id`; an item is its own.

```contract
component App
  state rows = ["Apples", "Bread", "Milk", "Tea", "Eggs"]
  action toTop
    scrollIntoView("top", behavior="smooth")
  action toItem(r: string)
    scrollIntoView(`row-${r}`, block="center")
  view
    column height="100%" display="flex" flex-direction="column"
      row gap=8 padding=8
        button press=toTop testId="to-top"
          text "Top"
        button press=toItem("Tea") testId="to-tea"
          text "Tea"
      scroll flex=1 min-height=0
        text "Groceries" id="top" role="heading" aria-level=2 padding=16
        for r in rows key=r
          text r id=`row-${r}` padding=16
```

- Every scroller above the element moves, so a horizontal strip inside a sheet or a form
  scrolls the form too. `block="nearest"` leaves a scroller that already shows the element
  where it is, and `inline` (`"start"`, `"center"`, `"end"`, default `"nearest"`) places it
  across a horizontal strip: ``scrollIntoView(`icon-${i}`, block="nearest", inline="start")``.
- A virtualized `list` (rows not built yet) scrolls to a row by its key:
  `scrollIntoView("list-id", key, block="center")`. A chat opens at its newest row with
  `scroll-start="end"` on a `list virtualized=true` on iOS, and `scrollFollowEnd=true` keeps it
  there as messages arrive, while the reader is at the end (`chat-thread`; a grouped list
  is never virtualized).
  To restore after remount, save `ScrollEvent.firstVisibleKey` and
  `firstVisibleOffset` in the app, then call `scrollIntoView("list-id", key, offset=within)`.
  The optional key is text; the offset is signed CSS pixels into the row on the list's axis.
- `scrollTop=y` on a scroller moves it only when `y` changes, so a second "top" does
  nothing; `scroll=moved` reports the offset (`action moved(x: number, y: number)`).

More: docs/contract-grammar.md#host-commands (`scrollIntoView`)

## loading: what shows before the data, and while it loads
names: spinner, skeleton, baked, bake, first-frame

A resource's `else` is its value until the first answer: `else empty()` is its shape's zero
(`false`, `""`, `0`, `[]`), so a `loaded: bool` the source always answers `true` tells the
first frame from an empty answer. `pending(r)` is true while a request is out, `failed(r)`
once one failed with no answer, and `current(r)` once what it shows answers its current
arguments: "loading" is `not current(r)`, so a refresh (`pending`, still current) keeps the
rows. `progress` with no `value` is the system spinner.

```contract
type Feed = {
  loaded: bool,
  error: string,
  titles: string[],
}

component App
  resource feed = loadFeed() as shape Feed else empty()
  action reload
    refresh feed
  view
    column padding=16 gap=8
      if failed(feed) || feed.error != ""
        text "Couldn’t load the feed." testId="feed-error"
        button press=reload testId="retry"
          text "Try Again"
      elif !feed.loaded
        progress aria-label="Loading" testId="feed-loading"
      elif feed.titles.length == 0
        text "Nothing here yet." color="-exact-secondary-label" testId="feed-empty"
      else
        for t in feed.titles key=t
          text t
```

- Declare HTTP reads as top-level `source` / `api` declarations (or local synced data as a
  Contract collection) when no custom JS logic is needed; when TypeScript data code is needed,
  export one named function per source from `app.ts` (or drop to Rust for compute-heavy work).
  Until a resource's first answer arrives, its `else` placeholder shows (`!feed.loaded` above).
- A refresh keeps the last answer on screen (`pending(feed)` is true meanwhile): show the
  spinner only while nothing is loaded.

More: docs/recipes/fetch-loading-error.md (typed HTTP reads, retained rows and retry)

## plural: a count with its noun ("1 card", "2 cards")
names: plurals, pluralize, count-noun

Choose the noun by the number: `` `${n} cards` `` reads "1 cards". A `fn` keeps the choice in
one place; `formatNumber(n, "decimal")` groups thousands.

```contract
fn cardsText(n: number) -> string = n == 0 ? "No cards" : n == 1 ? "1 card" : `${formatNumber(n, "decimal")} cards`

component App
  state due = 1
  state spots = 1
  view
    column padding=16 gap=8
      text cardsText(due) testId="due"
      text `${spots} ${spots == 1 ? "spot" : "spots"} left` testId="spots"
```

Contract has no `Intl.PluralRules`: a language with more forms gets its strings from the
data module.

## choice: one value from two to five (a preset, units, a period)
names: segment, segments, radiogroup, radio, segmented, segmented-control, segmentedcontrol, UISegmentedControl, checklist, multi-select, multiselect

Use a `radiogroup` to choose a value and a `tablist` to switch panels. Put one
`button role="radio"` per value in the row. Each press chooses its value and
`aria-checked` marks the current choice. On iOS each button keeps its own action
and test identifier. UIKit shows selection using the button’s style. On macOS,
a plain row of adjacent text choices with one selection can become a segmented
control. On the web the radio group has one Tab stop and arrow keys move the choice.

```contract
component App
  state tip = 18
  action pick(p: number)
    tip = p
  view
    column padding=16 gap=8
      row role="radiogroup" aria-label="Tip"
        for p in [15, 18, 20, 25] key=p
          button role="radio" aria-checked=(tip == p) press=pick(p) testId=`tip-${p}` flex=1
            text `${p}%`
      text `Tip: ${tip}%` testId="tip"
```

- Each option is one short `text` (or a symbol `image` with an `aria-label`); leave its
  look unsaid. A radio that paints itself (its own `background-color`, `border` or
  `border-radius`, LLP 1104 D2) makes the group your drawn control on every host, keys
  and all; `appearance="none"` on the `radiogroup` says so whatever the radios write. Six or more options, or labels that do not fit side by side at the largest text size (verify reads it): a `select` (`contract vocab select`). A setting on or off: `input
  type="checkbox" switch`.
- An item checked off (a to-do, a shopping list) is a plain `input type="checkbox"`: on iOS
  the checklist's circle, as Reminders draws it, never a switch. Several of a fixed set (a
  recipe's tags) is a list row each, a `button role="checkbox" aria-checked=…` that ends, when
  chosen, in `image "symbol:checkmark"` under an `if`: UIKit's checkmark. A state is the
  control's, never its label's (`✓ Dinner`).
- `state tip = 18 persist` keeps the choice across launches.

More: docs/recipes/persisted-setting.md

## select: one value from six or more, or from long labels (a picker)
names: picker, Picker, combobox, pop-up button, UIPickerView, NSPopUpButton

A `select` holds its `option "Label" value="x"` children, written out or from a `for`. Its
`value` is the chosen option's `value`; `change` hands the action that string. iOS draws a
pop-up button whose menu lists the options, the Mac a pop-up button, the web the browser's
select; in a grouped row after a `text` it is the row's accessory.

```contract
component App
  state course = ""
  action pick(v: string)
    course = v
  view
    list listStyle="inset-grouped" height="100%"
      section
        row
          text "Course"
          select value=course change=pick aria-label="Course" testId="course"
            option "None" value=""
            for c in ["Breakfast", "Lunch", "Dinner", "Snack", "Dessert", "Drinks"] key=c
              option c value=c
        footer
          text (course == "" ? "Choose a course." : `${course} it is.`) testId="picked"
```

```contract-test
test "a course is picked"
  type "course" "Dinner"
  expect text "picked" == "Dinner it is."
```

- In a test or a drive, `type` picks an option by its `value`; a tap does not open the menu.
- An option whose `value` is `""` stands for none chosen ("None", "Choose…"). Two to five
  short options are a `choice` (a segmented control).
- A `select` is no wider than what holds it (an implied `max-width: 100%`), however long its
  options. Beside a label in a row it keeps its width until the row is full: let the row
  wrap (`flex-wrap="wrap"`), or give the select `min-width=0` to shrink with the row.

## screen: a second screen, a list and its detail, and Back
names: navigate, navigation, navigationBack, back, detail, route, routes, router, list-detail, master-detail, deep-link, deep link, protocol_handlers, openURL, url-scheme, back button, back-button, back title, backButtonDisplayMode, headerBackTitle, backButtonTitle, backBarButtonItem, navigationBackTitle, large title, large-title, largeTitle, prefersLargeTitles, navigation bar, navigation-bar, navbar, UINavigationBar, phase, stage, anchor, hashchange, location.hash

A second screen is a route. `routes` gives each screen a path, the root draws `stack(nav)`, a
row `push`es its detail and `back` returns. That gives the web its Back (the browser's Back
pops the stack; Forward comes through `navigate`), a reload that keeps the place and a link to
every screen (`/recipe/Ramen` opens on that recipe, the list under it), and iOS its navigation
bar, Back button and edge swipe. Screens swapped by `if showingDetail` get none of these
(`lower-screen-by-state`).

```contract
routes nav
  recipes "/"
    recipe "/recipe/:name"

component App
  action open(name: string)
    nav = push(nav, path("recipe", name))
  action back
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "recipes"
          column navigationKey=`${e.id}` navigationScroll="list" position="absolute" inset=0 display="flex" flex-direction="column"
            header padding="8px 16px"
              text "Recipes" role="heading" aria-level=1
            list id="list" listStyle="inset-grouped" flex=1 min-height=0
              section
                for n in ["Pancakes", "Ramen", "Tacos"] key=n
                  button press=open(n) testId=`recipe-${n}`
                    text n
                    image "symbol:forward-chevron"
        if e.name == "recipe"
          column navigationKey=`${e.id}` position="absolute" inset=0
            header padding="8px 16px"
              text e.params.name role="heading" aria-level=2
            text "Two eggs, a cup of flour, a cup of milk." padding=16 testId="recipe-body"
```

- A window 900 px wide or more on the web shows the list beside its detail, as a split view
  does, with nothing to write: the first route's rows push (a `link`, or a `press` that writes the
  router) and draw the `forward-chevron`; a chevron on a row that only selects is decoration. A
  phone pushes. A row pressed while a detail shows pushes another; to swap the detail instead,
  `open` replaces when one shows: `nav = top(nav).name == "recipe" ? replace(nav,
  path("recipe", name)) : push(nav, path("recipe", name))`.
- The chevron is the row's last child with no colour or size of yours: UIKit's grey
  disclosure. A row that wraps (`flex-wrap`) at large text sizes wraps its parts in a `row
  flex=1 min-width=0 flex-wrap="wrap"` and leaves the chevron after it, at the trailing edge.
- Each route keeps its own scroll: a pushed screen opens at its top, and Back returns to the
  list where it was left. What an `if` swaps inside one route's scroll keeps that scroll's
  place, as a web page's does, so the stages a person moves through (a quiz's start, its
  questions, its results) are routes too; swapped by a state, the next stage opens where the
  last was scrolled to, part way down and under the bar. Build locations with
  `path("recipe", name)`; a route's parameters are strings (`e.params.name`). In tests, `clock settle` after each push and back. A form
  over the screen is a sheet (`contract vocab modal`).
- A fragment names a place on a screen, never another screen: `path("recipe", name) +
  "#steps"`, a `link href="#steps"` on the screen shown, or a deep link's `#steps` is the
  same visit with `fragment(e) == "steps"`. Once the route's data has arrived each host
  scrolls the route to its `id="steps"` (`top`, or no such id: its top; `logs` name a missing id); a
  return by Back or a tab keeps its place. A test opens there with `at "/recipe/Ramen#steps"`.
- A welcome shown at first launch only is not a second route: the main screen is the root
  route and shows the welcome while a `persist` flag is unset (docs/recipes/first-launch.md).
  A stack's first visit keeps its root route: `replace` to another route is refused there.
- A route's first child, a `header` holding one heading, is iOS's navigation bar: an
  `aria-level=1` heading is its large title, a lower level the inline title. A pushed route
  has the platform's Back button and edge swipe with nothing written; a control whose `id`
  is the root's `navigationBack` runs your action and titles the button. Draw neither
  (docs/contract-for-agents.md, the table of what each host draws).
- The Back button's title: exact3 leaves UIKit's default back button, which on iOS 26 and
  later is a bare chevron. For "‹ Settings", put a
  `button id="back" press=back` with `text "Settings"` (no `‹`: iOS draws it) in the pushed
  route's `header`, with `navigationBack="back"` on the root.
- A deep link (`protocol_handlers` in app.json, docs/recipes/app-json.md) arrives at `navigate`.
  In a session, open or deliver one directly (e.g. `exact open ios /p/sample%3A%2F%2Fp%2Fabc`, or
  `type <root> sample://p/abc` against the `navigate=` root node in an authored test; a path such
  as `/recipe/Ramen` works on every host).

More: docs/recipes/navigation-stack.md (a list, its detail, a create sheet, a delete alert)

## notfound: a location no route matches (404, an unknown page)
names: not-found, 404, unknown-route, unknown-url, missing-page

A location no route matches (a mistyped link, a stale bookmark) keeps its URL and shows "Page not
found" with a Go Home link: with no `notfound` line in `routes`, the compiler writes it and that
screen into your `for e in stack(nav)`. Write `notfound` (last, no path) to draw your own, a
route like any other. A detail whose id names nothing (`/recipe/999`) matches its route: say "No
such recipe" there, with a way back (`pattern list-detail`).

```contract
routes nav
  recipes "/"
  notfound

component App
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "notfound"
            text `Nothing at ${e.url}` testId="missing"
```

## modal: a form over the screen, with Save and Cancel
names: dialog, sheet, closedby, popup, grabber, sheet-grabber, prefersGrabberVisible, sheetCornerRadius, preferredCornerRadius

A form you lay out (fields, Save, Cancel) is a route presented as a sheet:
`navigationPresentation="modal"` on its root, its Cancel the control whose `id` the root's
`navigationBack` names, so the iOS swipe down and the web's Escape press it, and the screen
under it is inert. A question with buttons only is a `dialog role="alertdialog"`
(`contract vocab confirm`). A `dialog` you lay out yourself is a smaller thing: the web's and
macOS's modal `dialog`, and on iOS a sheet as tall as its content, with no bar. One whose own
`background-color` or `background-image` you write is your box, not the platform's: on iOS it is
HTML's top layer, over any sheet, centred, its own `animation` its entrance and, when an `if`
removes it, its `-exact-exit-animation` its exit.
`role="dialog"` on a `column` gets no Escape, focus or sheet anywhere. A `dialog` opens with
`showModal(id)` or `commandfor=id command="show-modal"` and takes no `open`: in HTML `open` alone
shows a dialog non-modally, and a dialog that state holds open is not available yet.

```contract
routes nav
  home "/"
    rename "/rename"

component App
  state name = "One"
  state draft = ""
  action open
    draft = name
    nav = push(nav, "/rename")
  action back
    nav = back(nav)
  action edit(v: string)
    draft = v
  action save
    name = draft.trim()
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 padding=16 gap=8
            text name testId="name"
            button press=open testId="rename"
              text "Rename"
        if e.name == "rename"
          column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0
            header display="flex" align-items="center" justify-content="space-between" padding="8px 16px"
              button id="back" press=back aria-label="Cancel" testId="cancel"
                image "symbol:close"
              text "Rename" role="heading"
              button press=save buttonStyle="bordered-prominent" aria-label="Save"
                disabled=(draft.trim() == "") testId="save"
                image "symbol:checkmark"
            input value=draft input=edit aria-label="Name" autofocus=true margin=16 testId="field"
```

- In tests, `clock settle` after the push and after Save. A sheet's height:
  `navigationDetent="medium"` (or `"fit-content"`, or `"45%"` of the sheet's maximum).
- A sheet's grabber is the platform's: iOS shows one on a sheet with several detents.
  `navigationGrabber="visible"` or `"hidden"` on the route says otherwise; draw none.
- A sheet's corners are the platform's: on iOS 26 and later a large sheet is rounded like
  the display and floats inset from the bottom edge, as UIKit's own does. A `border-radius`
  on the route is its corner radius (UIKit's `preferredCornerRadius`), which also runs a large sheet to the
  bottom edge.

More: docs/recipes/navigation-stack.md (a list, its detail, a create sheet, a delete alert)

## confirm: ask before what can't be undone (delete, close, cancel)
names: confirmation, alert, alertdialog, delete-confirmation, Alert, showModal, prompt, rename, action sheet, action-sheet, actionSheet, ActionSheetIOS, showActionSheetWithOptions, UIAlertController

A `dialog role="alertdialog"`: its `aria-label` the question, a `text` the message, each action
a `button` with `press` that also closes it, and one Cancel (a closing button with no
`press`). It is iOS's alert, the web's modal `dialog`, macOS's alert. Open it from an action
with `showModal(id)` (an action that asks first), or from a button with
`commandfor=id command="show-modal"`. It takes no `open`: in HTML `open` alone shows a dialog
non-modally, and a dialog that state holds open is not available yet.

```contract
component App
  state items = ["Milk", "Eggs"]
  state aimed = ""
  action ask(item: string)
    aimed = item
    showModal("remove")
  action remove
    items = items.filter(i => i != aimed)
  view
    column padding=16 gap=8
      for i in items key=i
        button press=ask(i) destructive=true testId=`delete-${i}`
          text `Delete ${i}`
      dialog id="remove" role="alertdialog" aria-label=`Delete ${aimed}?`
        text "This can’t be undone."
        button press=remove destructive=true commandfor="remove" command="close" testId="remove-confirm"
          text "Delete"
        button commandfor="remove" command="close" testId="remove-cancel"
          text "Cancel"
```

- Ask first for what can't be undone: a detail screen's Delete, Close Poll, Cancel Event, a bulk
  clear. A routine or recoverable step asks nothing: a row's swipe (`contract vocab swipe`), a
  row removed from a form being edited.
- Its rows are only text, actions and one Cancel; a form is a sheet (`contract vocab modal`).
  In tests, `clock settle` after it opens, then `tap "remove-confirm"`.
- A prompt (rename, a name for a new list) is the same alert with an `input` row:
  `input value=draft input=editDraft placeholder="Name"` among its rows. iOS's alert shows it
  as its own text field, macOS's `NSAlert` beneath its message; each keystroke is the input's
  `input`, so the action's `press` reads `draft`. Return presses the first action that is not
  destructive (nothing while it is disabled), unless the field has a `submit`, which then has
  Return alone. `disabled=(draft == "")` on Save dims it while the field is empty.
- An alert that only tells ("Couldn't save.") is a `text` and one closing button, no action:
  the platform's one-button alert. Set the message in state, then `showModal(id)`
  (`contract vocab error-alert`). Leave `closedby` unwritten: iOS has no dismissible form of it.
- An alert has no outside: Escape and Back cancel it (the Mac's one-button alert takes Return,
  not Escape, as AppKit's does), a tap beside it does nothing. Leave
  `closedby` unwritten; `closedby="any"` asks for the platform's dismissible form in its place
  (an action sheet on an iPhone, a dialog a click outside closes on the web).
- Several actions and no `text` make an action sheet (an "Open in…" chooser): from the
  bottom of an iPhone, its Cancel drawn, when it has a Cancel; a popover at its invoker
  when it has none.

More: docs/recipes/navigation-stack.md, docs/recipes/error-alert.md

## date: the date, the time and the day
names: day, today, clock, time, Date, exactTime

The date is `time.epochAtZero + now`: the reserved source `exactTime()` answers the launch's
epoch and the zone's offset, and `now` is state a `task` refreshes from `performanceNow()`
(milliseconds since launch) with `every(ms, action)`. A day's key is `formatDate(at,
time.utcOffset, "iso")`, `"2026-03-14"` in the person's own zone. The action that writes an
entry keys it from the instant of the write, not from the ticked `now`, which is display only
and can be a minute behind: just after midnight it is still yesterday.

```contract
type Time = {
  epochAtZero: number,
  utcOffset: number,
}

component App
  state now = 0
  state days = []
  resource time = exactTime() as shape Time
  derive shown = time.epochAtZero + now
  derive today = formatDate(shown, time.utcOffset, "iso")
  task tick mount
    every(60000, step)
  action step
    now = performanceNow()
  action log
    let at = time.epochAtZero + performanceNow()
    now = performanceNow()
    days = days.concat([formatDate(at, time.utcOffset, "iso")])
  view
    column padding=16 gap=4
      text formatDate(shown, time.utcOffset, "medium") testId="date"
      text formatTime(shown, time.utcOffset, "short") testId="time"
      text today color="-exact-secondary-label" testId="day"
      button press=log testId="log"
        text "Log"
```

- Store `at`, never `performanceNow()` alone: it restarts at 0 every launch. Tick a minute
  for a date, a second or less for a clock. Yesterday is `formatDate(shown - 86400000, …)`;
  keys compare as strings. After a DST change or a new zone, `utcOffset` is answered again
  before the next timer fires.
- Tests pin the clock: `epoch "2026-03-15T06:30:00Z"`, `time-zone "America/Los_Angeles"`,
  then `clock +3600000`; `clock +40000` past midnight, then a `tap`, writes before the tick.

More: docs/recipes/dates-and-days.md, docs/recipes/timers.md

## persist: keep a setting across launches
names: persisted, remember, localStorage, AsyncStorage, UserDefaults

A root `state` that ends in `persist` is read before the first frame and saved after every
change (the page's `localStorage`, `UserDefaults` on Apple): no data module, grant or JSON.

```contract
component App
  state goal = 2000 persist
  state units = "ml" persist
  action setGoal(g: number)
    goal = g
  view
    column padding=16 gap=8
      text `Goal: ${goal} ${units}` testId="goal"
      button press=setGoal(2500) testId="goal-2500"
        text "Set 2,500"
```

- Only a number, string or bool, or an option or list of one, up to 16 KB; records are app
  data, kept by a source (docs/recipes/files-and-grants.md). Only the root's state
  persists, keyed by its name. A test's `reload` relaunches on the same store; a drive
  keeps it across runs with the same `--storage s1` (on the web, with `--keep-storage` too).

More: docs/recipes/persisted-setting.md

## swipe: a list row's swipe actions
names: delete, swipe-actions, swipeActions, swipe-to-delete, swipeleft, swipeContent, swipeLeading, swipeTrailing, swipe actions

`delete=action` on a list row is its swipe to delete: a red Delete beside the row, which a
full swipe performs. On iOS it is UIKit's own swipe action; on the web and the Mac the row
scrolls to show it. `disabled` beside it keeps that row from deleting, and the row still
opens. The swipe deletes without asking, as iOS does where a deletion is routine or
recoverable (Mail, Notes, Reminders); an irreversible loss confirms, as a detail screen's
Delete or a bulk clear does, its action opening an alert (`contract vocab confirm`). In tests, `tap "item-Milk-delete"` presses it (the row's `testId` and
`-delete`).

```contract
component App
  state items = ["Milk", "Eggs"]
  action remove(item: string)
    items = items.filter(i => i != item)
  view
    list listStyle="inset-grouped" flex=1
      section
        for i in items key=i
          row delete=remove(i) testId=`item-${i}`
            text i
```

- Put `delete=` on a row in a list that runs down the page, including a grouped list's
  `section` (warning `lower-delete-row` elsewhere). Use `listStyle` to choose their style
  (`"inset-grouped"`, `"grouped"`, or `"plain"`), as in the example; `listStyle="none"` keeps
  rows of your own drawing, which are no cells.
- `swipeleft=action` and `swiperight=action` are not swipe actions: the node follows the
  finger and the one action runs when it lifts past 64 points, with no button revealed
  (a message's swipe to reply; `contract vocab swipeleft`). A row that shows Delete is
  `delete=`.
- Other actions than Delete (Pin, Flag, a leading action, several) are the long form: a
  horizontal snap `scroll` laid out as a row (`display="flex"`), naming its content
  (`swipeContent`) and its actions (`swipeTrailing`, `swipeLeading`: buttons' `id`s, inside
  the scroll after the content), each button with a `press` and a name. Or put them in the
  long-press menu (`contract vocab menu`). A Delete that the platform draws is `delete=`,
  not the long form; the long form is for a Delete you paint (below) or word otherwise, a
  handler that reads the press's event (`delete=` passes none), or a scroll you drive.

```contract
component App
  state items = ["Milk", "Eggs"]
  state pinned = ""
  action pin(item: string)
    pinned = item
  view
    list listStyle="inset-grouped" flex=1
      section
        for i in items key=i
          scroll swipeContent="row" swipeTrailing="pin" display="flex" padding-right=0
            overflow-x="scroll" overflow-y="hidden" scrollbar-width="none" scroll-snap-type="x mandatory"
            row id="row" width="100%" flex-shrink=0 scroll-snap-align="start" padding-right=16
              box-sizing="border-box"
              text i
            button id="pin" press=pin(i) aria-label="Pin" flex-shrink=0
              scroll-snap-align="start"
              image "symbol:pin"
```

- An action is UIKit's grey unless you colour it: `accent-color` on its button (Flag's
  `-exact-system-orange`, Archive's `-exact-system-indigo`; `destructive=true` is red). Its
  visible text is the label UIKit draws under the glyph: `image` then `text "Flag"` shows
  both, as Mail does; an image with only `aria-label` shows no label.
- UIKit draws its swipe actions itself (rounded on iOS 26 and later), whatever you paint.
  To keep painted actions (flush 76-point rectangles of your own colours), write
  `appearance="none"` on every control the row names: on iOS the row then swipes by its own
  scroll, as on the web, and keeps the swipe's behaviours: one row open at a time, a full
  swipe (past half the row) presses the outermost action, and VoiceOver reads each action as
  a custom action of the row's content.

More: docs/recipes/list-rows.md (search, filter, the long-press menu)

## task: a timer, once or repeating (every, after)
names: every, after, timer, interval, setInterval, setTimeout, debounce

A root `task` has one schedule: `every(ms, action)` repeats, `after(ms, action)` fires once,
`every(frame, action)` ticks once a display frame. `task t mount` runs from launch; `task t
when cond` only while `cond` holds, and `key=x` restarts it when `x` changes. The interval is
a literal number of milliseconds, and the action takes no parameters.

```contract
component App
  state seconds = 0
  task t mount
    every(1000, tick)
  action tick
    seconds = floor(performanceNow() / 1000)
  view
    text `${seconds}s` testId="n"
```

- A `derive` that reads `performanceNow()` is not read again as time passes: the tick's action
  writes it to state. In a test `clock +N` fires the timers; never wait in real time.
- Measure time, never count ticks: on a device, ticks missed while the app was suspended fire
  once, not once each.

More: docs/recipes/timers.md

## mutation: send a write and observe its reply
names: send, mutate, post, put, patch, request

A mutation holds its most recent shaped reply. Its value is `none` until a reply lands.
On the web, declare the write's HTTP method, URL and body in Contract. An action calls
it with `send`. Use `pending(name)` while the request is in flight. A shaped reply
refreshes the reads named in `refreshes` and runs the action named in `then`.
A second send replaces the outstanding request by default. Use `queue` to send one at
a time or `parallel` to accept replies as they arrive. Parallel sends have no `then`.

```contract
type Reply = {
  ok: bool,
}

source loadItems() -> string[]:
  url "https://items.example/items"

source addItem(name: string) -> Reply:
  url "https://items.example/items"
  method "POST"
  body json

component App:
  resource items = loadItems() as shape string[] else empty()
  mutation added as shape Reply refreshes items
  action add:
    send added = addItem("Milk")
  view:
    button press=add disabled=pending(added) testId="add":
      text `Add (${items.length})`
```

- One send of a mutation per path (`analyze-send-twice`): a second write needs its own mutation,
  `queue` or `parallel`. Read the reply with `match added { case some(r) => r.ok, case none => false }`.

More: docs/recipes/after-a-write.md

## resource: a read from the data module
names: sources, fetch, load, useEffect, useQuery, query, transient, no-store, volatile, ephemeral

`resource name = source(args) as shape T else empty()` reads a declared Contract `source` or
collection, a named export in `app.ts`, or a Rust source; arguments are state, so a change asks
again. Until answered it is `else empty()`. `pending(name)`: in flight; `failed(name)`: no answer;
`current(name)`: matches current args. `when cond` skips while false. Root only.

```contract
component App
  state q = ""
  resource hits = search(q) as shape string[] else empty()
  action edit(v: string)
    q = v
  view
    column gap=8
      input value=q input=edit aria-label="Search" testId="q"
      text `${hits.length} found` testId="n"
```

- Ladder (`Contract → .ts → Rust`): prefer declared `source`/collections; export one named function
  per source in `app.ts` when JS logic is needed; use Rust only when necessary. Answers match the
  shape strictly; `refresh name` re-reads. `transient` skips launch caching.

More: docs/recipes/fetch-loading-error.md

## source: one HTTP request declared in Contract (a GET, a GraphQL query), with no data module
names: declared, http, get, rest, endpoint, url, api, graphql, json, pointer

`source name(param: type) -> T` (or inside an `api` block) at the top of `app.contract` declares
an HTTP read or write directly in Contract: `url` (required; `{param}` puts the argument in,
encoded), `method` (`GET` unless named), `header "Name" "value"` (`{param}`, or `{secret:name}`
for a held secret), `body json` (the parameters as one JSON object) or `graphql "…"` (a `POST` of
the operation and its variables), and `pointer "/data/items"` (a JSON Pointer to the answer). The
engine makes the request, so an app whose sources are declared in Contract (or backed by a
declared collection) needs no `app.ts` and links no JavaScript runtime (`P9`). The URL's origin is
its grant. The answer reads the shape's fields by name and ignores the rest; an absent `option`
field is `none`.

```contract
type Current = {
  temperature_2m: number,
}

source weather(latitude: number, longitude: number) -> Current
  url "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}&current=temperature_2m"
  pointer "/current"

component App
  resource now = weather(52.52, 13.41) as shape Current
  view
    text `${now.temperature_2m}°` testId="temp"
```

- `failure(now)`: `offline`, `timeout` or `refused` as the network failed, `error` for a status
  outside 200–299 or a GraphQL `errors` (its `extensions.code` is `reason`), `shape` for an answer
  outside the shape. Custom transforms, token refresh, pagination, and offline queues use named
  exports in `app.ts`, or Rust when TypeScript cannot express the work well.
- A `send` may use one with `method "POST"` and `body json`; rename a field in a `derive`.

More: docs/recipes/declared-source.md

## match: take an option apart (some, none)
names: case, option, optional, null, undefined, nullable

There is no `null` and no truthiness: a value that may be missing is an `option<T>`, `some(x)` or
`none`, and `match` takes it apart with both arms, each once: as an expression, as a statement
in an action (`match o`, then indented `case some(v)` and `case none`), or as a view node. A
mutation's reply, `first(xs)` and `parseNumber(s)` are options.

```contract
component App
  state picked = none
  derive label = match picked { case some(p) => `Picked ${p}`, case none => "Nothing yet" }
  action pick
    picked = some("tea")
  view
    button press=pick testId="pick"
      text label testId="label"
```

- `if x` needs a bool, never an option: take it apart with `match`, or compare it.

## for: one node per item
names: each, forEach, v-for, list-render, index

`for item in items key=item.id` repeats its nodes once per item. The key, a string, number or bool,
unique and stable, is the row's identity: its state, focus and animation follow the item. A second
name binds the index: `for s, i in items key=s`. An action has no loops: reshape a list with `map`
and `filter` in a `derive`, or in the data source.

```contract
component App
  state items = ["Milk", "Eggs"]
  view
    column gap=4
      for s, i in items key=s
        text `${i + 1}. ${s}` testId=`row-${i}`
```

- A key that is the index (`key=i`) gives a row that moves or is deleted the wrong state: key by an id.

## if: show nodes only under a condition (else, else if)
names: when, else, conditional, v-if, ternary

`if cond` over indented nodes shows them while `cond` is true; `else if cond` and `else` follow
at its indent. The condition is a bool, with no truthiness (`xs.length > 0`, not `xs`).
A view and an action choose with `if`, an expression with `cond ? a : b`; `when` is a task's gate.

```contract
component App
  state n = 0
  action more
    n = n + 1
  view
    column gap=8
      if n == 0
        text "Nothing yet"
      elif n < 3
        text `${n} so far`
      else
        text "Plenty"
      button press=more testId="more"
        text "More"
```

- A component's view root is an element: wrap an `if` in a `column`.

## let: a name inside an action
names: local, const, variable

An action reads the state it started with, and its writes commit together, so `doubled = count * 2`
after `count = count + 1` uses the old `count`. `let next = count + 1` binds a local, read after
its declaration, in its block, never reassigned, and not a name already in scope.

```contract
component App
  state count = 0
  state doubled = 0
  action advance
    let next = count + 1
    count = next
    doubled = next * 2
  view
    button press=advance testId="advance"
      text `${count}/${doubled}` testId="result"
```

- A `let` reassigned (`type-let-reassign`) is a `state`, or choose the value where it is bound.

## fn: a function you write
names: function, functions, helper, util

`fn name(a: T, b: U): V = expr` at the top of a file is an effect-free, nonrecursive expression, called
positionally from a view, a `derive` or an action. It reads no state: pass what it needs. A call
of an action gives no value, so a value computed in more than one place is a `fn`.

```contract
fn tax(price: number, pct: number) -> number = price * pct / 100

component App
  state price = 40
  derive total = price + tax(price, 8)
  view
    text `${total}` testId="total"
```

- No loops: a list is reshaped with `map`, `filter`, `concat` and `slice`.

## shape: a record type, and the type of a data answer
names: record, struct, interface, typedef, model

`type Item = { field: type, ... }` declares a record; a type is `number`, `string`, `bool`,
`T?`, `T[]` or another shape. A record is built with every field named, `Item(id="1", ...)`,
and updated with postfix `item with { done: true }`. A resource's `as shape T` and a data
source's answer are this type.

```contract
type Item = {
  id: string,
  title: string,
  done: bool,
}

component App
  state item = Item(id="1", title="Milk", done=false)
  action toggle
    item = item with { done: !item.done }
  view
    button press=toggle testId="item"
      text `${item.title}: ${item.done ? "done" : "to buy"}`
```

- A shape has no optional fields and declares no methods: a field that may be missing is an `option<T>`.

## props: a component's inputs, and its children
names: prop, children, slot, inject, provide, component

A child `component` declares `props` as indented `name: type` lines (a type `action` takes a
handler) and is used with named arguments, `Tag(label="Tea", pick=choose("Tea"))`. The root is
the file's first component. A `slot` line in a child (after its `props`) and `children` in its view place the nodes
the caller indents under the use, as `Card` does. Props are read-only.

```contract
component App
  state chosen = ""
  action choose(t: string)
    chosen = t
  view
    column gap=8
      Card(title="Drinks")
        Tag(label="Tea", pick=choose("Tea"))
      text chosen testId="chosen"

component Card
  props
    title: string
  slot
  view
    column gap=4
      text title font-weight=600
      children

component Tag
  props
    label: string
    pick: action
  view
    button press=pick testId=`tag-${label}`
      text label
```

- Resources, mutations and tasks are the root's: a child takes their results as props.

## derive: a value computed from state
names: computed, memo, useMemo, selector, getter

`derive name = expr` is recomputed when what it reads changes. It is read-only, never assigned in an
action, and not state: whatever can be calculated from state is a derive, not a second `state`
kept in step. Cycles are refused.

```contract
component App
  state nums = [1, 5, 9]
  state min = 4
  derive big = nums.filter(n => n >= min)
  view
    text `${big.length} of ${nums.length}` testId="n"
```

- A derive is no timer: one that reads `performanceNow()` shows the time of its last recompute.

## action: what a press, an input or a key does
names: state, useState, handler, onClick, onPress, onChange, setState, reducer

`action name(params)` over indented statements: `x = expr` on its own state, `let`, `send`, `refresh`,
`if`/`else`, `match`, a host command, or a call of another action. No loops, awaits or returns; the
writes commit together. An event passes the arguments the handler captured, then its payload:
`press=add(1)`, `input=edit` (the new text), `change=toggle(i.id)` (the new bool).

```contract
component App
  state n = 0
  action add(by: number)
    n = n + by
  view
    row gap=8
      button press=add(1) testId="inc"
        text "+1"
      button press=add(-1) testId="dec"
        text "-1"
      text `${n}` testId="n"
```

- `state name = value` is what actions write; `persist` keeps it across launches.
- An action reads the state it started with: bind a value with `let` to read it after writing it.

## stepper: a count with plus and minus (a number field)
names: UIStepper, NSStepper, quantity, spin-button, increment, counter

`input type="number"` with `min`, `max` and `step` is a field with the platform's stepper
(UIStepper, NSStepper, the browser's spin buttons); the field stays editable;
`appearance="textfield"` drops the stepper. A count 1-99:

```contract
component App
  state qty = "1"
  action edit(v: string)
    qty = v
  view
    input type="number" min=1 max=99 value=qty input=edit aria-label="Quantity" testId="qty"
```

- The value is text, as any field's: a step is an `input` and a `change` with the new text, which a
  derive parses with `parseNumber` (`number-field`).
- A press adds `step` (1 unsaid), the value's unit: `step=50` for millilitres. A freely typed
  amount has no stepper: a plain `input` with `inputmode`.
- On iOS the stepper needs the field about 130 pt wide (`flex=1` in a row), else the field shows alone.
- A test types the value (`type "qty" "5"`); `agent … layout qty` gives `native.stepper`'s
  `increment` point, and `tap qty at <x> <y>` presses it.


## gradients: CSS backgrounds and masks
names: background-image, mask-image, repeating-linear-gradient

`background-image` takes `none` or up to four layers of `linear-gradient()`,
`radial-gradient()`, `conic-gradient()` and `repeating-linear-gradient()`.
`mask-image` takes one gradient. Each takes at most 64 colour stops.
A radial gradient is sized by an extent keyword or by radii: one px length
for a circle, two px or % lengths for an ellipse (`radial-gradient(120% 90% at 8% 0%, …)`).
Linear/radial stops take percentages, px lengths, or unitless zero, with two
positions allowed per colour. Omitted and mixed-unit stops are fixed up as
CSS specifies once the box size is known. Conic stops take percentages or angles.
Percentages outside 0–100%, negative radial lengths, other length units,
`calc()`, colour hints, repeating radial/conic gradients, `url()`, `image-set()`
and `cross-fade()` remain refused.

```contract
component Hatch
  view
    view width=320 height=200 background-color="#fcfcfc" background-image="repeating-linear-gradient(-45deg, transparent 0 4.243px, #e6e6e6 4.243px 5.657px)"
```

The period is the distance between the first and last fixed-up stops, measured
along the gradient line. `background-attachment` takes `scroll` or `fixed`;
`local` remains deferred. Each row paints its own background, so a repeated
hatch on separate rows does not establish one pattern across the list.

## menu: a pull-down menu of actions, and a long-press one
names: menus, popover, dropdown, pulldown, pull-down, popupmenu, menu at the click, popup at point, contextPopover, UIMenu, context menu, context-menu, contextMenu, UIContextMenuInteraction, menuitemradio, menuitemcheckbox, checkmark, menuOrder, preferredMenuElementOrder, menu order, reversed menu, menu section, section title, displayInline, sectionHeader

A menu is HTML's: a `column popover="auto" role="menu"` of `button`s, opened by a button's
`popovertarget` (on iOS a `UIMenu`; in a `header`, the bar item's pull-down). A long-press
menu is the same column, named by `contextPopover` on what is pressed, with
`contextmenu=` an action that notes which item it was. Each button closes it with
`popovertarget="<menu id>" popovertargetaction="hide"`.

```contract
component App
  state picked = ""
  state aimed = ""
  action sort(by: string)
    picked = by
  action aim(id: string)
    aimed = id
  action remove
    picked = `removed ${aimed}`
  view
    column
      button popovertarget="sort-menu" aria-label="Sort" testId="sort"
        image "symbol:more"
      column id="sort-menu" popover="auto" role="menu"
        button press=sort("name") popovertarget="sort-menu" popovertargetaction="hide" testId="by-name"
          text "Name"
        button press=sort("date") popovertarget="sort-menu" popovertargetaction="hide"
          text "Date"
      text "Row 1" contextmenu=aim("1") contextPopover="row-menu" testId="row-1"
      column id="row-menu" popover="auto" role="menu"
        button press=remove destructive=true popovertarget="row-menu" popovertargetaction="hide"
          text "Remove"
      text picked testId="picked"
```

- The menu's title is the popover column's `aria-label` (iOS: `UIMenu(title:)`).
- A checkmark: `role="menuitemradio" aria-checked=(sortKey == "name")` on the row (a toggle:
  `role="menuitemcheckbox"`).
- A row's second `text`, under the first (a block `button`, or `flex-direction="column"`), is
  its grey subtitle: `text "Name"` then `text "A to Z"`. Side by side they stay one title.
- An `hr` between rows starts a section; `destructive=true` paints a row red.
- A titled section is a `column role="group" aria-label="Your presets"` holding its rows, as
  WAI-ARIA groups a menu's items: iOS shows the title over the section
  (`UIMenu(title:options: .displayInline)`), the Mac a section header, Android, Linux and
  Windows a title row. The web draws the group as written, so to show the title there too,
  write it inside as `text "Your presets" id="mine"` and name it with `aria-labelledby="mine"`
  in place of `aria-label`: the native menus take that text as the title, not as a row.
- iOS puts the first row nearest the finger, so a menu opening upward from near the bottom
  of the screen shows its rows last first. `menuOrder="fixed"` on the trigger keeps them as
  written; `"priority"` always puts the first row nearest the finger.
- At the click, as `Menu.popup({x, y})`: the button's `press` action takes
  `e: MouseEvent`, keeps `e.clientX`, `e.clientY` (both 0 from a key; then leave the insets
  `auto`), and calls `showPopover("menu", source="button")`; the popover writes them as `left`
  and `top` with `margin=0` and no `position-area`. iOS keeps the menu on its invoker (LLP 1021 D2).

A test opens one with `tap "sort"`, a long-press one with `tap "row-1" contextmenu`, then
taps the item. A row whose `popovertarget` names another menu is its submenu.

## search: the bar's search field, filtering a list or querying a server, and a search tab
names: searchable, searchbar, search-bar, UISearchBar, UISearchController, search bar, search field, hidesSearchBarWhenScrolling, hideWhenScrolling, sticky search, search tab, UISearchTab, Tab(role: .search), automaticallyActivatesSearch

An `input type="search"` in a route's `header` is the bar's search field: on iOS UIKit's
search controller (a magnifier, a clear button, Cancel), on the web a field under the title.
Each keystroke is its `input`, and the list filters on the query, so there is no Search
button. No match is an `EmptyState` in the list's place (`pattern list-detail`).

```contract
routes nav
  home "/"

component App
  state query = ""
  state notes = ["Groceries", "Ideas", "Recipes"]
  derive shown = notes.filter(n => n.toLowerCase().includes(query.trim().toLowerCase()))
  action search(v: string)
    query = v
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationScroll="notes" position="absolute" inset=0
          header display="flex" flex-wrap="wrap" align-items="center" gap=8 padding="8px 16px"
            text "Notes" role="heading" aria-level=1 flex=1
            input type="search" value=query input=search placeholder="Search" aria-label="Search Notes"
              testId="search" width="100%"
          list id="notes" listStyle="inset-grouped" flex=1 min-height=0
            section
              for n in shown key=n
                row
                  text n
```

- On iOS the field scrolls away with the content while it is empty, as UIKit's does;
  `position="sticky" top=0` on the `input` keeps it shown (`hidesSearchBarWhenScrolling =
  false`, `hideWhenScrolling={false}`).
- `flex-wrap` and `width="100%"` give the field its own line on the web; iOS places it
  itself. A field in the content with a Search button beside it is a web form's, a tell.
- While the person searches, iOS hides the bar and its buttons
  (`hidesNavigationBarDuringPresentation`). In a sheet whose bar holds Save or Send, put the
  field in the content, above the list, so the bar stays; in a half-height sheet on iOS 26
  the bar's field also sits at the sheet's bottom edge.
- A test types the query: `type "search" "gro"`, and `type "search" ""` to clear it.

The same field queries a server when a `resource` takes the query as its argument: each
change asks again (`contract vocab resource`), and the list shows the answer. To ask only on
the keyboard's Search key (Return on the web and the Mac), as for a slow or costly server,
the field's `submit` copies the query into the state the resource reads:

```contract
routes nav
  home "/"

type Book = {
  id: string,
  title: string,
}

component App
  state query = ""
  state asked = ""
  resource found = searchBooks(asked) as shape Book[] else empty()
  action search(v: string)
    query = v
  action ask
    asked = query.trim()
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationScroll="books" position="absolute" inset=0
          header display="flex" flex-wrap="wrap" align-items="center" gap=8 padding="8px 16px"
            text "Books" role="heading" aria-level=1 flex=1
            input type="search" value=query input=search submit=ask placeholder="Search"
              aria-label="Search Books" testId="search" width="100%"
          list id="books" listStyle="inset-grouped" flex=1 min-height=0
            section
              for b in found key=b.id
                row
                  text b.title
```

- Live, as you type: `resource found = searchBooks(query)`, with no `submit`. A test types
  the query, then `clock data` before it reads the answer; on the Search key, `type "search"
  key "Enter"`.

More: docs/recipes/list-rows.md

**A search tab.** The root tab that says `rel="search"` (HTML's link type for "an interface
for searching") is the app's search tab, a destination of its own: it stays `role="tab"`, and is written last. On iOS 18 and later it is a
`UISearchTab` with the tab's own symbol and label; its root route's header `input
type="search"` is its field, which UIKit moves into the bar when the tab is selected. With
`autofocus` on that field, iOS 26 sets the tab apart at the bar's trailing end and opens the
field each time the tab is selected; without it, the tab is one among the others. The web,
the Mac's sidebar and the other hosts keep the tab where it is written.

```contract
routes nav
  tab home "/"
  tab find "/find"

component App
  state query = ""
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  action edit(v: string)
    query = v
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      display="flex" flex-direction="column"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
                header
                  text (e.name == "home" ? "Home" : "Speakers") role="heading" aria-level=1
                  if e.name == "find"
                    input type="search" autofocus value=query input=edit placeholder="Search speakers"
                      testId="speaker-search"
                scroll flex=1 min-height=0
                  text query
      row role="tablist"
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home")
          testId="tab-home" flex=1
          image "symbol:home"
          text "Home"
        button role="tab" rel="search" aria-controls="panel-find" aria-selected=(nav.tab == "find")
          press=pick("find") testId="tab-find" flex=1
          image "symbol:people"
          text "Speakers"
```

- A field on a list's own screen filters that list (`contract vocab search`); a search tab
  searches the app. Never push a route for the bar's search.
- `role="search"` on a tab  is refused: a tablist owns only tabs. A second
  `rel="search"`, or one not on the last tab, is a warning.
- A test taps the tab and types its field: `tap "tab-find"`, `type "speaker-search" "One"`.

More: docs/recipes/tabs.md

## menubar: adding commands to the Mac menu bar
names: -exact-menu, -exact-menu-remove, -exact-menu-keys

Use `-exact-menu` on a button to place a command in the key window's Mac menu bar.
Choose `app`, `about`, `file`, `edit`, `view`, `go`, `window` or `help`. Use
`none` to keep a shortcut without a menu item. A custom menu takes its literal
title from `-exact-menu="menu(Move To…)"`. Custom menus appear before Window
in order of first use. Items follow document order. A button with
`-exact-menu="separator menu(Message)"` starts a new group in Message.
The first item never gets a leading separator. Use standard ids for standard
menus and keep parentheses and surrounding whitespace out of custom titles.

The button's accessible label or text names its item. A shortcut is optional.
The first valid `aria-keyshortcuts` chord appears beside the item. A text editor
keeps ordinary typing and undo or redo. A disabled or inert button cannot run.
A true `aria-selected`, `aria-pressed` or `aria-checked` checks the item.
The placement also accepts `dock` beside a menu id or alone. A `status` hint
must stand alone (`lower-menu-status`, LLP 1133.025). Other hosts keep the ordinary button
and ignore the hint. The agent taps the button. A root
`-exact-menu-remove="show-tab-bar autofill close-all"` removes selected
standard items and their menu equivalents. The fixed ids are `close-all`, `autofill`, `show-tab-bar`, `show-all-tabs`, `enter-full-screen`,
`minimize`, `zoom`, `bring-all-to-front`, `show-previous-tab`, `show-next-tab`,
`move-tab-to-new-window`, `merge-all-windows`, `back` (Go ▸ Back), `forward` (Go ▸ Forward), `develop` (the
Develop menu; its chords stay), `paste-and-match-style`, `find`,
`spelling-and-grammar`, `substitutions`, `transformations`, `app-help` (Help ▸
*App* Help), `actual-size`, `zoom-in`, `zoom-out`, and `status-quit` (the
host's Quit ending a status item's menu).
The whitespace-separated list must be literal; unknown ids and nested use fail
with `lower-menu-remove`, naming the set. Empty removes nothing; duplicates
are harmless. The view’s root is a node, not a conditional. Root replacement and
window switching restore the appropriate menu. App buttons and other standard
items remain. Other hosts ignore removal (LLP 1021 §5.3).
A root `-exact-menu-keys="close-window=none"` keeps File ▸ Close Window with no
chord, so ⌘W reaches the page; declare `-exact-menu-remove="close-all"` with it,
or AppKit's Close All ⌥⌘W shows as a row of its own. `close-window=Meta+Shift+W`
gives it ⇧⌘W. `close-window` is the one id; the chord is one `aria-keyshortcuts`
chord with `Meta` that is not the host's or the system's own (⌘Q, ⌘W, ⌘H, ⌘M,
⌘-comma and the like). Another id, an id named twice, a chord without `Meta`, a
standard chord and nested use fail with `lower-menu-keys`. An app command with
the chord still takes it; without the declaration Close Window has ⌘W (LLP 1021
§5.3.3).

```contract
component App
  state message = ""
  action checkUpdates
    message = "Checking…"
  view
    column -exact-menu-remove="show-tab-bar autofill close-all"
      button "Check for Updates…" -exact-menu="app" press=checkUpdates testId="updates"
      text message
```
## ::placeholder: a text field's placeholder colour
names: placeholder, placeholder-color, -exact-placeholder-color, placeholderTextColor, ::before, ::after

CSS's `::placeholder { color }` is a block: `::placeholder` on its own line under an `input` or a
`textarea` (before its children; there a value may compute) or in a `style`, then `color=…`
indented beneath it. It admits `color` alone, with its own alpha; the field's own block wins over its
class's; without one each platform keeps its own placeholder colour (UIKit's, AppKit's, the
browser's).

```contract
style Field
  ::placeholder
    color="#6b7280"

component App
  state dark = false
  view
    column
      input placeholder="Search" aria-label="Search" class=Field
      textarea placeholder="Notes" aria-label="Notes"
        ::placeholder
          color=(dark ? "#9ca3af" : "#6b7280")
```

- Another property in the block (`font-style`, `opacity`) is refused; so is the block on any other
  element, which has no placeholder.
- `::before` and `::after` are refused: Contract has no generated box. Write what they would show as
  a child (a `text`, an `image`).

## glass: Liquid Glass, a material or a blur behind a box
names: Liquid Glass, liquid-glass, liquidGlass, material, materials, vibrancy, blur, frosted, UIVisualEffectView, UIGlassEffect, BlurView, GlassView, tintColor, glass tint, tinted glass, isInteractive, UIBlurEffect, dark blur, blur tint, blur intensity, intensity

Bars, tab bars, sheets and menus are the platform's, glass included: leave them unsaid. A
surface of your own takes `backgroundMaterial`: `"glass"` or `"glass-clear"` is
`UIGlassEffect` on iOS 26 and `NSGlassEffectView` on macOS 26; `"ultra-thin"`, `"thin"`,
`"material"`, `"thick"` and `"chrome"` (each with `-light` and `-dark`) are UIKit's materials,
`"dark"`, `"light"`, `"extra-light"`, `"regular"` and `"prominent"` its plain blurs (`UIBlurEffect`
`.dark` and so on: no material's grey wash, as 's `tint="dark"`), and `"sidebar"`,
`"menu"`, `"popover"`, `"hud-window"` the Mac's. On macOS, `"sidebar"` blends with the
content behind the window. Put the material on the box around a text, image, canvas or video so its content paints above the material.
The web and Linux draw a blur that approximates each. A glass button is `buttonStyle="glass"` or
`"prominent-glass"`, and `glassGroup=<points>` on a box merges the glass inside it as
`GlassEffectContainer` does. On iOS a glass a tap adds to a group grows out of the
nearest glass within that spacing, and one it removes is drawn back into it.

```contract
component App
  view
    column height="100%" background-color="-exact-system-teal"
      row backgroundMaterial="glass" border-radius=24 margin=16 padding=12 gap=8
        button buttonStyle="glass" aria-label="Play" testId="play"
          image "symbol:play"
        text "Now playing"
```

- CSS's `backdrop-filter="blur(12px) saturate(1.8)"` blurs what is behind on the web, macOS
  and Linux; iOS draws a fixed light material for it, so a surface meant for iPhone says
  `backgroundMaterial`, which wins when both are written.
- A material's strength is the platform's: UIKit's blurs take no radius or intensity, so there
  is no "dark at 40%" ('s `intensity` holds a paused animation part way). To darken
  the blurred result, put the content in one child that fills the box and paints the colour,
  as each host draws a material under the box's children:
  `column backgroundMaterial="dark" border-radius=16` holding
  `column flex=1 border-radius=16 padding=12 background-color="rgba(14,16,21,0.5)"`. The
  box's own `background-color` is no way to do it, as each host differs: iOS paints it under
  the blur, so it colours what is blurred; the Mac's material covers it; the web and Linux
  paint it in place of the material's tint.
- A navigation bar's buttons share one glass capsule on iOS 26; `buttonStyle="glass"` on
  each gives it a capsule of its own (`contract vocab bar-buttons`).
- `-exact-glass-tint="rgba(10,12,16,0.55)"` tints the glass itself (`UIGlassEffect.tintColor`);
  a `background-color` is painted behind it. Glass reacts to a finger on a box with a `press`;
  `glassInteractive=false` keeps it still, `true` makes it react without one.

## bar-buttons: the navigation bar's buttons, grouped or each in its own capsule
names: bar button, bar-button, barbuttons, UIBarButtonItem, sharesBackground, headerRight, headerLeft, toolbarItem, ToolbarItem, ToolbarItemGroup

The buttons of a route's `header` are its bar's items: those before the heading lead, those
after it trail. iOS 26 puts adjacent ungrouped buttons on one shared glass capsule.
`buttonStyle="glass"` on a bar button gives it a capsule of its own (`sharesBackground =
false`), and a `row role="group"` around some keeps those on one capsule, set apart from the
next group. Leave their size, colour and padding unsaid. A button whose face is drawn as
written (a status dot beside its label, or a label in a `font-family` of yours) keeps its
left and right padding as room inside its capsule.

```contract
routes nav
  home "/"

component App
  state n = 0
  action add
    n = n + 1
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          header
            text "Patterns" role="heading" aria-level=1
            button popovertarget="sort-menu" buttonStyle="glass" aria-label="Sort" testId="sort"
              image "symbol:sf/arrow.up.arrow.down"
            button press=add buttonStyle="glass" aria-label="New" testId="new"
              image "symbol:add"
          column id="sort-menu" popover="auto" role="menu"
            button press=add popovertarget="sort-menu" popovertargetaction="hide"
              text "Date Added"
          text `${n}` testId="n"
```

- A `popovertarget` button is the bar item's pull-down menu (`contract vocab menu`). Write the
  menu beside the header; one written in it is still its button's menu, never more bar buttons.

More: docs/contract-for-agents.md, "Bar buttons, glass and the search field"

## haptics: a tap the hand feels
names: haptic, vibrate, vibration, Haptics, impactAsync, selectionAsync, notificationAsync, UIImpactFeedbackGenerator, UISelectionFeedbackGenerator, UINotificationFeedbackGenerator, sensoryFeedback,

On the web, `-exact-press-haptic` requests vibration when the primary pointer goes down
on a control. Use `"selection"`, `"impact-light"`, `"impact-medium"`, `"impact-heavy"`,
`"impact-soft"` or `"impact-rigid"`. The browser decides whether to vibrate. The button
runs its action on release.

```contract
component App:
  state n = 0
  action add:
    n = n + 1
  view:
    button press=add -exact-press-haptic="impact-light" testId="add":
      text `${n}`
```

For iOS and Android, call `haptic(kind)` in the action. It plays after the action commits.
An action can also report an outcome with `"success"`, `"warning"` or `"error"`.
Use `exact check web`, `exact check ios` or `exact check android` to check the app for its host.

## status-bar: the phone's status bar icons, and hiding the system bars
names: status bar, statusbar, setStatusBarStyle, UIStatusBarStyle, preferredStatusBarStyle, system-bars-hidden, statusBarHidden, prefersStatusBarHidden, prefersHomeIndicatorAutoHidden, autoHideHomeIndicator, immersive

`status-bar-style="light-content"` (light text, for a dark surface), `"dark-content"` or
`"auto"` on any node, bound to state if it changes, sets the status bar on iOS and Android;
of what the bar sits over, the declaration painted on top wins. `auto` follows the winner's
scheme; no valid declaration follows the page's scheme. Android's navigation bar icons
follow the page's scheme independently (LLP 1105 D7). Android's modal routes are covering
pages, with no native sheet detent or transition completion; see host/android/README.md,
Edge to edge. `status-bar-animation="fade"` fades a change on iOS alone. Other hosts ignore
both properties.

`system-bars-hidden=true` (or `=toyOpen`) hides the status bar and auto-hides the home
indicator on iOS, and hides the status and navigation bars on Android (a swipe from the edge
shows them for a moment), while that node's screen is under them, resolved the same way: a
`fullscreen` route's wins over the stack, a `medium` sheet's does not (iOS), and a
descendant's `false` shows them again.

More: docs/contract-for-agents.md (`status-bar-style`, `system-bars-hidden`)

## toast: a message that shows for a moment
names: Toast, snackbar, Snackbar, burnt

No host has a toast control, iOS included. A brief message is an overlay: a root child after
the page (after the `tablist` in a tab app) shown while state holds the message, and a
`task … when` that clears it with `after(ms, action)`.

```contract
component App
  state toast = ""
  action save
    toast = "Saved"
  action hide
    toast = ""
  task dismiss when toast != "" key=toast
    after(2000, hide)
  view
    column height="100%"
      button press=save testId="save"
        text "Save"
      if toast != ""
        text toast position="absolute" bottom=32 left=16 right=16 padding=12 border-radius=12 text-align="center"
          backgroundMaterial="thin" box-shadow="0 4px 16px rgba(0, 0, 0, 0.2)" pointer-events="none"
          aria-live="polite" testId="toast"
```

- A material takes the colour of what is behind it, so over a page of its own colour (a thin
  material on a white page) only its shadow sets it apart; the shadow reads in both schemes.

- In a tab app it stands above the tab bar: `bottom="calc(6rem + env(safe-area-inset-bottom))"`
  clears the bar on every host at every text size (the web's bar is 3.5rem tall and grows
  with the text; iOS 26's floating bar ends about 84 points above the screen's bottom).
- `pointer-events="none"` lets taps through to what it lies over while it shows. verify
  takes such an announcement (out of flow, `aria-live`, letting taps through) as lying over
  the page by design, so a test may end while it shows.
- The action the task runs clears the message whatever it reads: a gated task is armed at
  commits, not by the clock (docs/agent-pitfalls.md, "A gate reads state at commits").

## titlebar: a row beside the Mac's traffic lights
names: titlebar-area, titlebar-area-x, titlebar-area-y, titlebar-area-width, titlebar-area-height, title-bar, traffic-lights, trafficLightPosition, window-controls-overlay, hiddenInset

Window Controls Overlay's `env(titlebar-area-x|y|width|height)` is the part of the title
bar the page may draw in, beside the window's controls. On the Mac, under
`viewport-fit="cover"`, it is AppKit's title bar less the traffic lights: in a 900-point
window `78 0 822×32` with a left-to-right title bar, `0 0 822×32` with a right-to-left one.
It is all zero in full screen and while the session's toolbar fills the title bar.
Once navigation history retains a toolbar, it stays (LLP 1115.000, retention as built).
In a single-location app, a root header can bring a toolbar before history retains
one; it goes away when that header hides or its route says `navigationBar="none"`.
With no stack, or before any route has shown a bar while all mounted routes say
`navigationBar="none"`, navigation brings no toolbar. An authored toolbar or sidebar
can still supply one.
Elsewhere the area is undefined: in a browser tab, on iOS, Linux and Windows, and on a
Mac window that does not cover its title bar. Give each a fallback.
`"display_override": ["window-controls-overlay"]` in `app.json` gives a Mac window the
platform's tall title row (an empty unified toolbar, about 52 points) while it shows no
toolbar of its own, whatever `viewport-fit` says, and the area is that row beside the
traffic lights; `exactViewport().displayMode` is then `window-controls-overlay`.

```contract
component App
  view
    main viewport-fit="cover" display="flex" flex-direction="column" width="100%" height="100%"
      row margin-left="env(titlebar-area-x, 0px)" width="env(titlebar-area-width, 100%)" height="env(titlebar-area-height, 0px)" align-items="center"
        text "Drafts" role="heading" aria-level=1
      scroll flex=1 min-height=0 padding=16
        text "Body"
```

- Nothing moves the traffic lights or sets the row's height: the title bar is AppKit's.
- More: docs/contract-grammar.md (lengths).

## share: the share sheet, with a link, words, a file or a picture of an element
names: share-sheet, sharesheet, UIActivityViewController, NSSharingServicePicker, navigator.share, Share.share, Sharing.shareAsync, shareAsync, share-card, share-image, share-png

`share(title=, text=, url=, files=)` opens the system share sheet with the Web Share API's
arguments. Each `text`, `url` and file is its own item: the sheet's header counts them ("1
Link and 1 Image") and every target receives all of them. Pass what the button names: a
Share Card button the picture alone, a Share Link button the `url`. A `files` entry `"#id"`
is a PNG of that element as drawn now, named by `title` (else by the id), so `title` names
the file a person receives; `title` is otherwise the subject Mail takes.

```contract
type Page = {
  canSharePictures: bool,
}

component App
  state name = "untitled"
  resource page = exactPage() as shape Page
  action shareCard
    share(title=`sample-${name}`, files=["#card"])
  action shareLink
    share(url=`https://example.com/p/${name}`)
  view
    column padding=16 gap=12
      column id="card" padding=16 border-radius=12 background-color="#111111"
        text name color="#ffffff"
      if page.canSharePictures
        button press=shareCard testId="share-card"
          text "Share Card"
      button press=shareLink testId="share-link"
        text "Share Link"
```

- The PNG above is `sample-untitled.png`, the one item in the sheet, as a ported app's
  `Sharing.shareAsync(file)` shares it.
- A picture is iOS's and the Mac's; the web refuses one by name, so offer it where
  `exactPage().canSharePictures` holds. An `app:/` file needs the `fs.read` grant
  (`contract vocab files-and-grants`).
- More: docs/contract-grammar.md (host commands), LLP 1125 D12.

## use: an app in several `.contract` files
names: import, imports, export, exports, require, include, multiple files, several files, split

A file's names are its own declarations and those its `use` lines list: `use A, B as C from
"./file.contract"`. Any component, shape, `fn`, style, keyframes or timeline can be named;
there is no `export`, and nothing comes along unnamed: a name `parts.contract` itself uses is
this file's only once its own `use` line names it. `app.contract` stays the root, its first
component the app. A name another file declares is unknown here until a `use` line names it;
`contract fmt --uses app.contract` writes every file's missing `use` lines.

```text
// parts.contract
component Tag
  props
    label: string
  view
    text label padding="2px 8px"

// app.contract
use Tag from "./parts.contract"

component App
  view
    Tag(label="New")
```

More: docs/contract-grammar.md (`use`, its paths and packages)

## members: a component's members written in another file
names: members file

`members "./typing.contract"` in a component's body stands for the block that file declares
under `members App`, as if written at that line: `state`, `derive`, `resource`, `mutation`,
`action`, `task` and `sequence`. The once-only sections (`props`, `view`) stay in the
component. Beside its block, the file may declare shapes, `fn`s and components: its block
calls them as they are, and another file, the root among them, names them on a `use` line.

```text
// app.contract
use TypingRow from "./typing.contract"

component App
  members "./typing.contract"
  view
    column
      input value=typing input=typed aria-label="Message"
      TypingRow(who=typing)

// typing.contract
members App
  state typing = ""
  action typed(v: string)
    typing = v

component TypingRow
  props
    who: string
  view
    text who
```

More: docs/contract-grammar.md (members files)

## svg: a vector drawing (an icon, a chart, a QR code)
names: Svg, vector, SvgXml, Path, Circle, Rect, drawing

An `svg` is SVG's, children and attributes by SVG's names: `viewBox`, `path d=…`, `rect`,
`circle`, `line`, `polyline`, `polygon`, `g transform=…`, `fill`, `stroke`, `stroke-width`,
`stroke-linecap`. Any attribute may be computed (a path's `d` from a `fn`, a `fill` from
state or a theme token), `if` and `for` work among its children, and keyframes animate its
geometry.

```contract
component App
  state on = false
  action flip
    on = !on
  view
    button press=flip aria-label=(on ? "Pause" : "Play") testId="play"
      svg width=24 height=24 viewBox="0 0 24 24"
        if on
          rect x=6 y=5 width=4 height=14 rx=1 fill="currentColor"
          rect x=14 y=5 width=4 height=14 rx=1 fill="currentColor"
        else
          path d="M8 5v14l11-7z" fill="currentColor"
```

- An icon the platform has is `image "symbol:<role>"`, drawn from each host's own set; a one-colour
  SVG file is an `app.forma` icon (docs/recipes/symbols.md), and an `.svg` asset is an
  `image` source too.
- A `foreignObject` draws on the web only; on every host, place a box over the `svg`.

More: apps/svg-gallery/app.contract (each element and attribute, drawn alike on every host but `foreignObject`)

## env: a setting app.ts reads, from the build or from a launch (import.meta.env)
names: import.meta.env, process.env, .env, .env.local, dotenv, environment variable, launchEnvironment, SIMCTL_CHILD, API_BASE_URL

`env()` in a length is CSS's: the concept `safe-area`. A setting is a name in app.json's `env`
read in a top-level `const` of app.ts: `const API = import.meta.env.API_BASE_URL ??
'http://127.0.0.1:8080'`. Its value is the build's, inlined into the module: the environment,
then `.env.local`, then `.env` beside app.json, then the default. Every value is public.

`{ "name": "API_BASE_URL", "launch": true }` in `env` lets a launch replace it (a test, a
benchmark, a debugger): the same read takes a non-empty value from the launched process's
environment on Apple, Linux and Windows, and the build's on Android and the web. It is fixed
for the launch.

- iOS simulator: `SIMCTL_CHILD_API_BASE_URL=http://127.0.0.1:9000 xcrun simctl launch <udid> <bundle-id>`
- XCUITest: `app.launchEnvironment["API_BASE_URL"] = "…"` before `app.launch()`
- A phone: `xcrun devicectl device process launch --environment-variables '{"API_BASE_URL": "…"}' --device <id> <bundle-id>`
- macOS, Linux, Windows: the process's environment (`API_BASE_URL=… ./app`)
- Grants are fixed at build, so a grant over a marked name is refused: grant what a launch may
  name (`net.fetch https:`, `net.fetch http:`, or each origin). A `fetch` to its origin outside
  them is refused naming the setting.
- A native module is not the way to read one: this read holds the value before the module's
  first request.

More: docs/reference.md ("A setting a launch gives")

## safe-area: the notch, the status bar and the home indicator
names: env(), safe-area-inset, safe-area-inset-top, safe-area-inset-bottom, safe-area-inset-left, safe-area-inset-right, SafeAreaView, useSafeAreaInsets, safeAreaInsets, notch, home indicator, home-indicator, --exact-safe-area-inset-top, --exact-safe-area-inset-bottom, --exact-safe-area-inset-left, --exact-safe-area-inset-right, bar height, navigation bar height, headerHeight, useHeaderHeight, -exact-safe-area, ignoresSafeArea, contentInsetAdjustmentBehavior

Inside a route, leave it unsaid: the host keeps the route's content clear of the status bar
and its bars (UIKit's inset on the route's scroller, else the route's padding), and a
scroller's end clear of the home indicator, as a hand-built screen is. `env()` is CSS's, in
any length (`padding-bottom="calc(env(safe-area-inset-bottom) + 16px)"`). On a native host
under the default `viewport-fit="auto"` it is 0, so `env()` padding inside a route adds
nothing; under the root's `viewport-fit="cover"` it is the device's insets, and a route's
content goes under the bar unless its column pads `env(safe-area-inset-top)`. On the web it is
the browser's. `env(-exact-layout-margins-inset-left)` is UIKit's layout margin.

`var(--exact-safe-area-inset-top)` (and `-right`, `-bottom`, `-left`) is the safe area where
the box is (LLP 1123 D9): inside a route, a tab or a sheet its own, the status bar, the bars
and a large title included, as UIKit's `safeAreaInsets` and `useHeaderHeight` give it; outside every route the screen's, even where `env()` is 0. A
background under the navigation bar is `margin-top="calc(-1 * var(--exact-safe-area-inset-top))"
padding-top="var(--exact-safe-area-inset-top)"` on a box at the route's top. A route's
clearance adds to its own padding unless that padding reads the inset (then the larger
counts), and `-exact-safe-area="top"` (or `none`, or other edges) on the route turns it off,
as `ignoresSafeArea`: a scroller at the route's top then starts under the bar, and
its first box pads `var(--exact-safe-area-inset-top)` itself. A box may set
`--exact-safe-area-inset-bottom="0px"` for its subtree.

- A scroller's last row sits its `padding-bottom` above UIKit's inset: subtract the inset
  from the original's gap rather than adding `env(safe-area-inset-bottom)`.

More: docs/agent-pitfalls.md ("Native presentation and navigation (iOS)"), docs/contract-grammar.md (length strings)

## var: a design token by CSS's `var(--name)`, and a stylesheet's custom properties
names: var(), custom-property, custom-properties, tokens.css

`var(--name)` in a style row is the token `name` of the app's design (`app.forma`, or a root
`theme`), and compiles exactly as writing `name` does: folded, or on the web `var(--x-name)`
where the token varies by an app mode. It is the build's reference, not the browser's: no
stylesheet redefines it, and every host draws it. A name the design lacks is refused, naming
the tokens the row could take, whether or not a fallback is written, so a misspelt name never
ships the fallback; a declared name's fallback is ignored and warned (`forma-var-fallback`).

```contract
theme
  ink = "light-dark(#1d1d1f, #f5f5f7)"
  card = "light-dark(#f2f2f7, #1c1c1e)"

component App
  view
    column background-color="var(--card)" padding=16 gap=8
      text "Tonight" color="var(--ink)"
      text "3 patterns" color="ink"
```

- `contract forma import css tokens.css` writes `:root` custom properties into `app.forma`
  between `// forma:import tokens.css` and `// forma:end`. A `prefers-color-scheme: dark`
  override makes a `light-dark()` pair. Import again to replace that block. If the importer
  refuses a scope such as `.dark` or `[data-theme]`, or a value built around a `var()`,
  it names the offending property and writes nothing.
- A token of another kind (`color="var(--space)"` for a length) is refused as its name is.
- JavaScript's `var`, a name inside an action, is `let` (`contract vocab let`).

More: docs/recipes/forma.md, docs/recipes/theme.md

## media: a layout by width, where CSS has `@media`
names: @media, responsive, media-query, media-queries, breakpoint, breakpoints, matchMedia, container-query

There is no `@media` rule. Most layouts by width need none, as in CSS: a grid of
`repeat(auto-fill, minmax(min(100%, 12rem), 1fr))` columns, or flex items that wrap at a basis
(`flex-wrap="wrap"` and `flex="1 1 280px"`), fit as many columns as the width holds. To choose by
width, read the viewport and branch: `viewport.width >= 640` is `@media (width >= 640px)`. A
rendered page that compares it carries the comparison as a media query, so a page waiting for the
reader wakes where the width differs.

```contract
type Viewport = {
  width: number,
}

component App
  resource viewport = exactViewport() as shape Viewport
  view
    column gap=16 padding=16
      column display="grid" grid-template-columns="repeat(auto-fill, minmax(min(100%, 12rem), 1fr))" gap=12
        for n in ["Bulbasaur", "Ivysaur", "Venusaur"] key=n
          text n testId=`card-${n}`
      if viewport.width >= 640
        text "Side by side" testId="wide"
      else
        text "Stacked" testId="narrow"
```

More: docs/recipes/responsive-columns.md

## css: CSS without a stylesheet (a class, a global style, tokens.css)
names: stylesheet, style-sheet, global-css, global-styles, app.css, index.css

There is no stylesheet and no selector: each CSS property is an attribute of the element it
styles, by CSS's name and value (`padding=16`, `font-family="Georgia, serif"`). Properties CSS
inherits are inherited, so `font-family` and `color` on the root reach every text below it. A
`style Name` block at file scope is a class that an element takes with `class=Name`; its own
attributes win over the class's. A stylesheet's custom properties become the app's design:
`contract forma import css tokens.css`, then `var(--name)` names one (`contract vocab var`).

```contract
style Card
  border-radius=12 padding=16 gap=8

component App
  view
    column font-family="Georgia, serif" gap=12 padding=16
      column class=Card testId="card"
        text "Bulbasaur"
      column class=Card padding=8 testId="tight"
        text "Ivysaur"
```

More: docs/recipes/web-look.md

## cache: keeping an API's answers (HTTP caching, memoizing)
names: caching, http-cache, cache-control, max-age, memoize, memoization

A data source's `fetch` keeps each answer as long as its HTTP headers allow (`Cache-Control:
max-age` or `s-maxage`, `stale-while-revalidate`), as a browser's HTTP cache does: in the
browser by the browser, and in `serve`'s renders by one cache every request shares, so a page made
only of answers still fresh is served again without rendering. Write no cache of your own: a data
module has no clock or timer to expire one, and on the server each render runs it afresh, so its
module state lasts one render. An API that sends no `Cache-Control` is asked every time; to cache
its answers, have it say how long they keep.

More: docs/recipes/rest-backend.md

## rtl: an app in Arabic, Hebrew, Persian or Urdu (right to left)
names: right-to-left, RTL, dir, bidi, I18nManager, isRTL, forceRTL, writing-direction, layout-direction

An app's direction comes from the strings table it shows (LLP 1060): with `strings/ur.json`
shown, the web's document is `lang="ur" dir="rtl"`, and a native host lays out and reads aloud
right to left, so rows and alignment mirror with no `direction` written. The table shown is the
one for the person's language, else the base. The base is `en` unless app.json names another,
so an app only in Urdu says:

```json
{ "strings": { "base": "ur" } }
```

`strings/ur.json` then holds every key a `t("key")` reads, as `{"title": "سلام"}`. Without
that line, a build with no `strings/en.json` is refused (`strings-base-missing`). On the web the
agent's `state` shows the page's as `language {"lang":"ur","dir":"rtl"}`.

`direction="rtl"` is CSS's, for one box: it mirrors that box's content and leaves the page's
`lang` and `dir` alone. Use it for a run that reads against the page, as `direction="ltr"` on a
phone number in Arabic text.

More: docs/contract-for-agents.md (`t`, `setLocale`)

## data: typed build-time static data from `.json`, `.md`, or `.txt`
names: static-data, from, fixture-data

Top-level `data <name>: <Type> from "./path"` reads a relative `.json`, `.md`, or `.txt` file
inside the app or package root at compile time (<= 16 MiB), validates JSON strictly against
Contract `shape`, `enum`, `T?`, `T[]`/`T[N]`, and `where` refinements (refusing unknown and
duplicate keys with exact JSON Pointer diagnostics), and lowers with zero new opcodes and no
JavaScript runtime (`LLP 1234`).

- Import across `.contract` files with `use items from "./catalog.contract"`.
- Combine with `render=build pages=items.map(i => i.slug)` to prerender 0-JS static web pages (`contract vocab pages`).
- `.md` and `.txt` bind `string` (or `where !isEmpty` string); on `!live` static pages, `text(a.body, markup="markdown")` settles at build time with 0 B JS.

More: docs/recipes/shipped-data.md (`web/AUTHORING.md`)

## pages: data-driven static route prerendering (`render=build pages=…`)
names: prerender, static-pages, ssg, static-routes

On a single-parameter `render=build` route, `pages=<expr>` accepts a pure compile-time `string[]`
expression (over literals, `fn`, and `data` bindings), evaluated once at compile time (`LLP 1235`).
`exact --static-web build` emits `<prefix>/<slug>/index.html` for every enumerated slug, supports
`"web_host": "exact-path"`, settles per-page Markdown with 0 B JS on stateless pages, and enforces
closed-domain routing so unenumerated slugs fall through to `notfound` / `404.html` identically
across Rust and Web.

```contract
routes nav:
  home "/" render=build HomePage
  article "/articles/:slug" render=build pages=["intro", "guide"] ArticlePage
  notfound render=build NotFoundPage

component App:
  view:
    column:
      outlet

component HomePage:
  view:
    main:
      link(href=path("article", "intro")):
        text("Intro")

component ArticlePage(slug: string):
  view:
    article:
      h1(slug)

component NotFoundPage:
  view:
    main:
      h1("Missing")
```

- Refuses impure expressions, invalid segments (`""`, `".."`, `"a/b"`), NFD case-folded duplicates,
  collisions with literal routes or redirects, and values exceeding 4,096 per route / 16,384 per app.
- Recorded builds with `--previous` enforce URL continuity (`web.url-continuity`): add a `redirect`
  before removing a previously published slug.

More: web/AUTHORING.md (`docs/recipes/website.md`)
