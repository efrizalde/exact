# Interactions across hosts

Text fields, buttons, dialogs and long lists work on the web, iOS, Android, macOS and Linux. Run `exact check <host> app.contract` to check your controls and events. Some hosts accept an event without sending it yet. This guide points out those cases.

[Browser interactions](../../@main/web/INTERACTIONS.md) covers what only the web does, such as input made before the page's script runs, keyboard shortcuts on buttons and tooltips.

## Forms and controlled inputs

A control shows a state through `value` or `checked`, and an event's action stores the new value in that state. `input` fires as the value changes, and `change` when the person commits it, such as when they pick an option. Enter in a text field fires `submit`: Contract has no `form` element.

```contract
component Signup:
  state name = ""
  state plan = "free"
  state seats = 1
  state news = false
  state sent = ""
  action typeName(v: string):
    name = v
  action choosePlan(v: string):
    plan = v
  action chooseSeats(v: number):
    seats = v
  action toggleNews(v: bool):
    news = v
  action send:
    sent = name
  view:
    column gap=8:
      input value=name input=typeName submit=send aria-label="Name"
      select value=plan change=choosePlan aria-label="Plan":
        option "Free" value="free"
        option "Team" value="team"
      input type="range" min=1 max=20 value=seats input=chooseSeats aria-label="Seats"
      input type="checkbox" switch checked=news change=toggleNews aria-label="Email me news"
      button "Sign up" press=send
      if sent != "":
        text `Welcome, ${sent}` role="status"
```

- A text field or a `select` passes a `string`, a range a `number`, and a checkbox or switch a `bool`. An optional last parameter of type `InputEvent` adds the selection and the kind of edit.
- `textarea` takes the same `value`, `input` and `change` as a text field.
- iOS refuses a plain checkbox. Use `input type="checkbox" switch` for a switch. Android accepts the switch, range and `select` above but does not draw native widgets for them yet. See [Controls on each host](controls.md).
- The web, iOS and Linux refuse `input type="radio"`. Use a `select` for one choice among several.
- Linux supports `input type="date"` and `input type="time"`. You can type a value or use the picker.

## Focus and selection

`focus` and `blur` fire when a control gains and loses focus, and `autofocus=true` focuses a control when it appears. The `focus("id")` action moves focus to the element with that `id`, and `blur()` removes it.

```contract
component Search:
  state query = ""
  state typing = false
  action typeQuery(v: string):
    query = v
  action clear:
    query = ""
    focus("search")
  action entered:
    typing = true
  action left:
    typing = false
  view:
    column gap=8:
      input id="search" value=query input=typeQuery focus=entered blur=left autofocus=true aria-label="Search"
      button "Clear" press=clear
      text (typing ? "Typing" : "Not typing")
```

- Every host sends `focus` and `blur`. The web, iOS, macOS and Linux carry out `focus("id")` and `blur()`. Android accepts them, but does not move focus yet.
- `selectText("id")` selects a field's text on the web and macOS. `setSelectionRange` and `setRangeText`, and the `select` and `selectionchange` events, are web only.

## Keyboard

`keydown` and `keyup` call an action with the key's name and an optional `KeyboardEvent` with the modifier keys. On the web, `preventDefault()` in the action stops the browser's default handling of the key.

```contract
component Keys:
  state last = ""
  action pressed(key: string):
    last = key
  view:
    column gap=8:
      input keydown=pressed aria-label="Type here"
      text `Last key: ${last}`
```

- The web, macOS and Linux send `keydown` and `keyup`.
- iOS sends hardware keyboard presses to the focused editor or a page listener. It runs `keycapture` from the outside in, then `keydown` from the target out. UIKit still handles native editing. iOS does not send `keyup`.
- Android accepts both events, but does not send them yet.

A button's `aria-keyshortcuts`, such as `"Control+K Meta+K"`, names the keys that press it. On the web, the manifest's `web_shortcuts` turns it on (see [Declare editor shortcuts](../../@main/web/INTERACTIONS.md#declare-editor-shortcuts)). macOS and Linux press a button whose `aria-keyshortcuts` names the keys.

## Dialogs, menus and sheets

A `dialog` opens with `command="show-modal"` on a button, or the `showModal("id")` action, and closes with `command="close"` or the `close("id")` action. Its `close` event calls an action, and `closedby="any"` lets a click outside or Escape close it. Every host draws a dialog.

A `dialog role="alertdialog"` is the platform's alert, such as iOS's. Its `aria-label` is the question, a `text` the message, each action a `button` with a `press` that also closes it, and one Cancel button that only closes it:

```contract
component Notes:
  state deleted = false
  action remove:
    deleted = true
  view:
    column gap=8:
      button "Delete" command="show-modal" commandfor="confirm"
      dialog id="confirm" role="alertdialog" aria-label="Delete the note?":
        text "This can't be undone."
        button "Delete" press=remove commandfor="confirm" command="close"
        button "Cancel" commandfor="confirm" command="close"
      if deleted:
        text "Deleted" role="status"
```

A menu is a `column popover="auto" role="menu"` of buttons, which a button's `popovertarget` opens. Each item closes it with `popovertarget` and `popovertargetaction="hide"`.

```contract
component Sort:
  state by = "name"
  action sort(v: string):
    by = v
  view:
    column gap=8:
      button "Sort" popovertarget="sort-menu"
      column id="sort-menu" popover="auto" role="menu":
        button "Name" press=sort("name") popovertarget="sort-menu" popovertargetaction="hide"
        button "Date" press=sort("date") popovertarget="sort-menu" popovertargetaction="hide"
      text `Sorted by ${by}`
```

- The web, macOS, Android and Linux draw a standalone menu like the one above. iOS refuses a standalone menu in the page body, and draws a native menu only in a routed navigation bar (`header` `row role="group"` inside a `navigationKey`) or as a long-press context menu on a routed `link`.
- A long-press menu is the same column, named by `contextPopover` on the element, with a `contextmenu` action. The web, macOS and Android draw it on elements, and iOS draws it on routed `link` elements.
- A route with `navigationPresentation="modal"` is a sheet. The web, iOS, macOS and Android present it, and Linux refuses it. `contract vocab modal` shows one.

## Scrolling

A `scroll` element scrolls its content. Its `scroll` event calls an action with the horizontal and vertical offsets, and `scrollend` fires when scrolling stops. `scrollIntoView("id")` scrolls an element into view.

```contract
component Chapters:
  state offset = 0
  action moved(x: number, y: number):
    offset = y
  action toEnd:
    scrollIntoView("end")
  view:
    column gap=8:
      button "Go to the end" press=toEnd
      text `Scrolled ${offset}`
      scroll height=200 scroll=moved:
        column gap=8:
          text "Chapter 1" height=120
          text "Chapter 2" height=120
          text "Chapter 3" height=120
          text "The end" id="end"
```

- Every host sends `scroll` and `scrollend`.
- Android refuses `scrollIntoView` for an element. The list form, `scrollIntoView("list-id", key)`, scrolls to a row of a virtualized list on the web, iOS, macOS and Linux. Android accepts it, but does not scroll yet.
- `scrollBy("id", x, y)` works on the web, iOS and macOS.
- There is no `scrollTo`.

### Pull to refresh

`refresh` on a `list` or a `scroll` calls an action when the person pulls down, and `refreshing` shows the spinner while it is true. Only iOS draws pull to refresh. The web, macOS and Linux refuse it, and Android accepts it but draws nothing yet.

## Long and grouped lists

A `list virtualized=true` draws only the rows on screen. It needs one direct `for` with a `key`, a `height` and an `estimated-item-height`. `reachend` calls an action as the person nears the end, which suits loading the next page.

```contract
type Item = {
  id: string,
  title: string,
}

component Feed:
  state items: Item[] = [Item(id="1", title="First"), Item(id="2", title="Second")]
  state asked = 0
  action more:
    asked = asked + 1
  view:
    list virtualized=true height=400 estimated-item-height=48 reachend=more:
      for i in items key=i.id:
        row height=48:
          text i.title
```

A grouped list, such as a settings screen, is a `list` with a `listStyle` of `"inset-grouped"`, `"grouped"` or `"plain"`, and a `section` for each group. `delete` on a row is its swipe to delete.

```contract
component Groceries:
  state items: string[64] = ["Milk", "Eggs"]
  action remove(item: string):
    items = items.filter(i => i != item)
  view:
    list listStyle="inset-grouped":
      section:
        for i in items key=i:
          row delete=remove(i):
            text i
```

- Every host draws a virtualized list and sends `reachstart` and `reachend`.
- iOS, macOS and Android draw swipe to delete. The web and Linux refuse it.
- The web refuses a `list` with a `for` that is not virtualized.

### Card insets

A list with `listStyle="inset-grouped"` leaves space on both sides of each rounded card. By default, the platform chooses that space. On iOS it can change when the controller reports its margins.

Use `cardInset` to fix the space inside the list. In this two-column meal editor, the list already has 16-point margins. With `cardInset=0`, the first card starts 16 points from the left edge of the panel, even before the controller reports.

```contract
component Meal:
  view:
    row width="100%" height="100%":
      list listStyle="inset-grouped" cardInset=0 flex=1 min-width=1 margin-left=16 margin-right=16:
        section:
          header:
            text "Amount"
          row:
            text "One serving"
      column flex=1 min-width=1:
        text "Nutrition per serving"
        text "Protein 12 g"
```

Write a nonnegative number literal. With `cardInset=8`, the card starts 24 points from the panel edge. Headers and footers add the platform’s row inset to the card inset on each side. Padding on a header or footer overrides that side’s default. The list still respects safe areas. The `"grouped"` style keeps its platform margins.

## Drag and drop

A `link` with `draggable=true` and a `dataTransfer` is a drag source. An element with `dropAccept` and a `drop` action is a drop target. iOS, macOS and Linux carry drags from source to target. The web refuses them, and Android accepts them but does not start a drag yet.

On Linux the drop target needs a source in the same app. Give both the same literal type, such as `dataTransfer=DataTransfer(text="Peak", type="x-exact/card", data="item-41")` on the link and `dropAccept="x-exact/card"` on the target.

To let the person reorder the rows of a virtualized list, give each row a grip with `reorderFor` naming the list and `touch-action="none"`, and give the list a `reorderdrop` action. The web, iOS, Android and Linux reorder rows. macOS accepts it but does not reorder yet.

## Gestures and pointer events

| Event | Calls its action | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- | --- |
| `longpress`, `dblclick` | After a long press, or a double click or tap | Yes | Yes | Not yet | Yes | Yes |
| `swipeleft`, `swiperight` | On release after a sideways drag of at least 64 points by default | Yes | Yes | Not yet | Yes | Yes |
| `hover` | With `true` and `false` as the pointer enters and leaves | Yes | Yes | Yes | Not yet | Yes |
| `pan` | With the distance moved | Yes | Yes | Yes | Refused | Refused |
| `pointerdown`, `pointermove`, `pointerup` | With a `PointerEvent` | Yes | Refused | Yes | Refused | Refused |
| `wheel` | With a `WheelEvent` | Yes | Refused | Refused | Refused | Refused |

"Not yet" means that `exact check` accepts the event, but the host does not send it yet.

Declare the gesture on the element that handles it. For a left swipe, use `gesture="swipe(left)" swipeleft=remove`. Linux refuses `touch-action="pan-y"` but accepts this gesture. On Linux, `longpress` works as the first step of a hold and drag (`gesture="long-press(duration=0.35); pan; sequence(0, 1)"`), and `dblclick` works on a photo with `gesture="photo-transform(min-scale=0.6, max-scale=3.0); tap(taps=2); simultaneous(0, 1)"`.

See [Motion and gestures](motion.md#gestures) for the gesture clauses, their defaults and examples of drag handles.

### Track one hold

On the web, Exact sends `pointerdown`, `pointermove` and `pointerup` only for the primary pointer. With two fingers down, lifting the first ends the hold. The second finger doesn't take over. Contract's `PointerEvent` has no `isPrimary` field, and both touches can report `button == 0`.

Bind all three handlers on the same control for pointer capture on the web. The control keeps receiving moves and the release even if the pointer leaves its bounds. Save `e.pointerId` on `pointerdown` and handle only the moves and release that match it.

Use `pointerup` to clear the hold and `press` to activate the button. A tap sends `pointerup` followed by `press`. If the browser interrupts a captured touch, the button gets `pointerup` without `press`. In both cases, `e.buttons` is zero on `pointerup`.

On macOS, the same pattern works with the mouse. If the window loses focus during a hold, the button gets one `pointerup` and no `press`.

```contract
component Talk:
  state held: number? = none
  state status = "Ready"
  action start(e: PointerEvent):
    if held == none:
      held = some(e.pointerId)
      status = "Holding"
  action move(e: PointerEvent):
    if held == some(e.pointerId):
      status = `Holding at x = ${e.offsetX}`
  action finish(e: PointerEvent):
    if held == some(e.pointerId):
      held = none
      status = "Ready"
  action openChat:
    status = "Chat open"
  view:
    column:
      button "Talk" pointerdown=start pointermove=move pointerup=finish press=openChat
      text status
```

## Haptics

The `haptic(kind)` action plays a haptic on iOS. `kind` is `"selection"`, `"success"`, `"warning"`, `"error"` or an impact such as `"impact-light"`. The web refuses it, and the other hosts accept it and play nothing.
