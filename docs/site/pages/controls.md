# Controls on each host

Write a control in Contract with its HTML name, such as `button`, `select` or `input type="range"`. Add an ARIA role where needed, such as `role="tablist"`. A host can accept a control before it can draw it. The table shows both results for the five hosts that `exact check <host>` supports. [Web elements and styles](../../@main/web/ELEMENTS-AND-STYLES.md) covers the HTML and CSS that the web host writes for each element.

## Which control each host draws

| Control | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- |
| Button (`button`) | Yes | Yes | Yes | Yes | Yes |
| Text field (`input`) | Yes | Yes | Yes | Yes | Yes |
| Text area (`textarea`) | Yes | Yes | Yes | Yes | Yes |
| Switch (`input type="checkbox" switch`) | Yes | Yes | Yes | Not yet | Yes |
| Checkbox (`input type="checkbox"`) | Yes | Refused | Yes | Not yet | Yes |
| Radio button (`input type="radio"`) | Refused | Refused | Not yet | Not yet | Refused |
| Picker (`select`) | Yes | Yes | Yes | Not yet | Yes |
| Slider (`input type="range"`) | Yes | Yes | Yes | Not yet | Yes |
| Date or time (`input type="date"`, `type="time"`) | Yes | Yes | Yes | Not yet | Yes |
| Date and time (`input type="datetime-local"`) | Yes | Refused | Not yet | Not yet | Refused |
| Colour (`input type="color"`) | Yes | Not yet | Refused | Not yet | Not yet |
| File (`input type="file"`) | Refused | Yes | Not yet | Refused | Yes |
| Progress bar (`progress value=…`) | Yes | Yes | Yes | Not yet | Yes |
| Spinner (`progress`) | Yes | Yes | Yes | Not yet | Yes |

"Refused" means `exact check` refuses the control, and "Not yet" means `exact check` accepts it without drawing a native widget yet. Each host draws these controls where the table says "Yes":

- **Web:** `<button>`, `<input>`, `<textarea>`, `<input role="switch">`, `<select>`, and `<progress>`.
- **iOS:** `UIButton`, `UITextField`, `UITextView`, `UISwitch`, `UIButton` with `UIMenu` (picker), `UISlider`, `UIDatePicker`, `UIDocumentPickerViewController`, `UIProgressView`, and `UIActivityIndicatorView`.
- **macOS:** `NSButtonCell`, `NSTextField`, `NSTextView`, `NSSwitch`, `NSButton` checkbox, `NSPopUpButton`, `NSSlider`, `NSDatePicker` (date or time), a drawn bar (progress), and `NSProgressIndicator` (spinner).
- **Android:** `EditText` for text fields and text areas, and canvas-drawn buttons. On controls marked "Not yet", TalkBack still reads the control's role and state.
- **Linux:** `GtkButton`, `GtkEntry`, `GtkTextView`, `GtkSwitch`, `GtkCheckButton`, `GtkDropDown`, `GtkScale`, `GtkProgressBar`, and `GtkSpinner`. A date or time button opens an editable field with a calendar or hour and minute lists. A file button opens a `GtkFileDialog`.

## Buttons

A `button` uses the host's default appearance. Styles such as `width`, `margin`, `opacity` or `flex-grow` keep that appearance. A `background-color`, a border or a corner radius turns it into a plain box that draws your styles. `appearance="none"` asks for the plain box even without those styles. `appearance="auto"` asks for the default appearance, and `exact check` refuses it with a background (`lower-button-style-attr`).

```contract
component App:
  state count = 0
  action add:
    count = count + 1
  action addFive:
    count = count + 5
  action reset:
    count = 0
  view:
    column gap=8 padding=16:
      text `Count: ${count}`
      button "Add one" press=add
      button "Add five" press=addFive background-color="-exact-secondary-background" border-radius=8 padding=12
      button "Reset" destructive=true press=reset
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. "Add one" and "Reset" use the host's buttons, and "Add five" is a plain box.

`destructive=true` marks a button that deletes or discards. The web draws its text in the system red, and Linux gives the button GTK's `destructive-action` style. An alert's action on iOS, macOS and Android, and a menu item on iOS, take the platform's destructive style.

`buttonStyle` names one of iOS's button configurations: `plain`, `gray`, `tinted`, `filled`, `borderless`, `bordered`, `bordered-tinted`, `bordered-prominent`, `glass`, `prominent-glass`, `clear-glass` or `prominent-clear-glass`. iOS draws all twelve. Before iOS 26, the four glass styles draw as `bordered` or `bordered-prominent`. macOS draws only the glass styles, and Android gives them a fill. Both keep their own button for the other eight. The web accepts `buttonStyle` and ignores it, and Linux refuses it. A `buttonStyle` with a `background-color` is refused on every host (`lower-button-style`).

## Switches, pickers and radio buttons

Use a switch for a setting that is on or off: iOS refuses a plain checkbox. For one choice among several, use a `select`. The web, iOS and Linux refuse `input type="radio"`, and macOS and Android do not draw it yet.

```contract
component App:
  state wifi = false
  state plan = "free"
  action setWifi(v: bool):
    wifi = v
  action choosePlan(v: string):
    plan = v
  view:
    column gap=8 padding=16:
      input type="checkbox" switch checked=wifi change=setWifi aria-label="Wi-Fi"
      select value=plan change=choosePlan aria-label="Plan":
        option "Free" value="free"
        option "Team" value="team"
      text `Plan: ${plan}`
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. A `select` holds only `option`s, directly or through `for`, `if` and `match`, and an `option` belongs in a `select` (`lower-option-parent`).

### State-bound attributes on the web

From state, the web host updates text, a control's `value` or `checked`, an image's source and `aria-invalid`. `exact check web` refuses `disabled`, `aria-selected`, `aria-checked` or `aria-pressed` bound to state, such as `disabled=(count >= 3)` (`web.static-required`). iOS, Android, macOS and Linux accept them, and every host accepts a literal, such as `disabled=true`.

To pass on every host, write the control twice with literal values and pick one with `if`. The tab bar in the next section does this.

## Tabs and segmented choices

A tab bar is a `row role="tablist"` of `button role="tab"` buttons, each with `aria-selected`, and a `role="tabpanel"` for the content. A segmented choice is a `role="radiogroup"` of `button role="radio"` buttons, each with `aria-checked`. Written with `if` in the same way, a segmented choice passes on every host and can stand in for radio buttons.

```contract
component App:
  state tab = "day"
  action pick(v: string):
    tab = v
  view:
    column gap=8 padding=16:
      row role="tablist" aria-label="Range":
        Tab(label="Day", selected=(tab == "day"), choose=pick("day"))
        Tab(label="Week", selected=(tab == "week"), choose=pick("week"))
      column id="panel" role="tabpanel":
        text (tab == "day" ? "Today" : "This week")

component Tab:
  props:
    label: string
    selected: bool
    choose: action
  view:
    if selected:
      button role="tab" aria-selected=true aria-controls="panel" press=choose:
        text label
    else:
      button role="tab" aria-selected=false aria-controls="panel" press=choose:
        text label
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux.

- On the web, the arrow keys move focus between the tabs of a `tablist`: left and right, or up and down with `aria-orientation="vertical"`.
- On Linux, the arrow keys move to the next or previous `tab` or `radio` button in its group and press it.
- On macOS, a `tablist` or `radiogroup` is an `NSSegmentedControl` when it holds two or more native buttons with the matching role, and neither the group nor its buttons have a background or border of their own or a key or hover action.

Exact supplies no arrow keys for other group roles, such as `listbox` and `toolbar`. `exact check` warns `lower-role-keys` unless the group or its members have a `keydown` action.

## Sliders and progress

`input type="range"` follows HTML's rules. `min` is 0 and `max` is 100 by default, and a `max` below `min` becomes `min`. `step` is 1 by default, and `step="any"` removes it. A value is held between `min` and `max` and moved to the nearest step from `min`. A range with no `value` shows the midpoint.

`progress` with a `value` is a bar, and without one a spinner. `max` is 1 unless it is a number above 0, and `value` is 0 unless you give one, held between 0 and `max`.

```contract
component App:
  state volume = 50
  action setVolume(v: number):
    volume = v
  view:
    column gap=8 padding=16:
      input type="range" min=0 max=100 step=5 value=volume input=setVolume aria-label="Volume"
      progress value=0.4 aria-label="Upload"
      progress aria-label="Loading"
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. A range and a progress bar fill the width they are given. `width="auto"`, or a parent that shrinks to fit its content, gives them their own width instead. A `select` is no wider than the element that holds it.

## Accessible names and roles

`exact check` refuses a control with no name on every host. A control is a button, a link, a text field, a checkbox or switch, a radio button, a slider, a date or time picker, a file picker, a `select` and each of its `option`s, and any element with a widget role, such as `role="tab"`. Its name is the first of:

1. A non-empty `aria-labelledby`.
2. A non-empty `aria-label`.
3. For a button, a link, an option or a role named from its content: the text inside it, or an image inside it with an `alt`.

A `placeholder` is not a name, and neither is a symbol's own name, so a button that holds only `image "symbol:add"` needs an `aria-label`. A control with `aria-hidden` needs none. [`lower-control-unnamed`](../../@main/diag/REFERENCE.md#lower-control-unnamed) reports a control that nothing names, and [`lower-control-image-unnamed`](../../@main/diag/REFERENCE.md#lower-control-image-unnamed) a control that shows only an image.

Linux refuses `aria-labelledby`, so name a control with `aria-label` in an app that ships on Linux. Linux also refuses `aria-valuetext` and `aria-activedescendant`.

A `role` must be an ARIA role: `exact check` refuses a misspelt one, such as `role="buton"` (`lower-unknown-role`). iOS and macOS refuse some roles:

| Roles | Refused on |
| --- | --- |
| `article`, `combobox`, `figure`, `img`, `meter`, `navigation`, `note`, `region`, `search`, `toolbar`, `tooltip`, and `slider` on a button | iOS and macOS |
| `listbox`, and `menuitem` or `option` on a button | iOS |

These roles pass on every host: `alert`, `group`, `heading`, `list`, `listitem`, `progressbar`, `radiogroup`, `separator`, `status`, `tablist` and `tabpanel`, and on a button, `button`, `checkbox`, `link`, `radio`, `switch` and `tab`.

## Accent colour on controls

An `accent-color` on a control or on an element around it, or an `AccentColor` token in the app's [Forma design](forma.md), sets a control's accent colour. Some hosts keep the platform's accent on some controls, such as macOS on a switch or a slider. `exact check` warns `forma-unreachable` for each, but only for the hosts that the app ships: the keys under `host` in `app.json`.

```contract
component App:
  state on = false
  action setOn(v: bool):
    on = v
  view:
    column gap=8 padding=16 accent-color="-exact-system-green":
      input type="checkbox" switch checked=on change=setOn aria-label="Wi-Fi"
      input type="range" min=0 max=10 value=5 aria-label="Level"
```

With `"host": {"ios": {"minimumOS": "17.0"}, "macos": {"minimumOS": "14.0"}}` in `app.json`, this app passes `exact check` on the web, iOS, Android, macOS and Linux, with a warning that macOS draws the switch and the slider in the system accent. Without the `host` keys, `exact check` does not warn.

## Content helpers

`exact:content` is a library of Contract components for an app's content that comes with Exact. Import a part by name with `use`, and call it with parentheses and every prop. Props have no defaults: pass `none` for an option you leave out.

```contract
use EmptyState from "exact:content"

component App:
  state count = 0
  action add:
    count = count + 1
  view:
    column flex=1:
      if count == 0:
        EmptyState(symbol="symbol:sparkles", title="No habits yet", message="Add one to start a streak."):
          button "Add a habit" press=add
      else:
        text (count == 1 ? "1 habit" : `${count} habits`)
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. `EmptyState` draws a centred symbol, a title and a message, with the `button` you indent under it. The library's other parts, `Badge`, `StatBar`, `RowText`, `AnswerTile`, `SummaryCard`, `RingProgress`, `DoneMark` and `RoundButton`, do not pass `exact check` on every host yet.
