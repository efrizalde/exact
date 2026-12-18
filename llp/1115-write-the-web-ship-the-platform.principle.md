# LLP 1115: Write the web, ship the platform

**Type:** Principle
**Status:** Active
**Systems:** every host (iOS, macOS, tvOS, Android, Linux, Windows, the web); the kernel's style defaults; the Contract compiler's lowering; the agent docs and `exact new`
**Related:** LLP 1172 (P7), LLP 1177 (D6; the adapters' fidelity cases), LLP 1172.001 (E9, E11), LLP 1172.015 (E11, E15); LLP 1095 (platform colours, the first instance of this principle), LLP 1104, LLP 1079.000, LLP 1030, LLP 1116, and this principle's host documents LLP 1115.000, LLP 1115.001 and LLP 1115.002

## Summary

**What the author writes is CSS. What the author leaves unsaid is the platform's. What the author writes wins.**

Precedence, for every value a host presents: **author > platform > CSS default.** One test settles a dispute: *would someone who knows the platform notice?* If so it is a **tell**, and the platform's answer wins.

The reference is a screen built by hand for that platform, on the same OS version. On iPhone it is a screen built with UIKit or SwiftUI following Apple's Human Interface Guidelines. On the Mac it is a hand-built app in AppKit or SwiftUI, chosen for each presentation (LLP 1115.002 D1). Each platform likewise; on the web it is a carefully built web app (§3). It is never Chrome's rendering of the same source.

A person's accessibility settings come before the author where a hand-built app would apply them: Bold Text weights the system font even under an authored weight. The full order is the person's accessibility settings, then the author, then the platform, then CSS's default (LLP 1115.000 D12.3).

The web stays what the author writes (the vocabulary, the layout model) and where the author works (the dev loop). It is not what the user sees.

Where a host chooses between the platform's control and one Exact paints, the choice is tested in the surface that contains the control, not on the control alone (D10).

Native quality includes how the app moves and responds: 120 FPS during high-impact interaction on flagship phones, the display's supported rate on desktop, even pacing and low response latency, with static content idle (LLP 1079.000). A readout of these names its evidence; display-link callbacks alone do not establish that a frame was presented.

## 1. Why

A person who opens an Exact app on an iPhone compares it, without meaning to, with every other app on that iPhone. A grey that is `#8e8e93` instead of `secondaryLabel`, 16-point body text beside a 17-point field, a back chevron that is missing until the author remembers to declare one: each is small, and each says "this was not made here". When unsaid values come out looking like a web page, authors and agents paint headers, tab bars and segmented controls by hand, in hex, and the result is a tell in every colour scheme and OS release that follows.

A web standard protects two things that stay: one vocabulary that authors and agents already know, and one layout oracle, so that hosts cannot disagree about a box. It is wrong to extend it to presentation, where the browser's defaults are themselves one platform's.

## 2. The three layers

| Layer | Who decides | Examples |
|---|---|---|
| **Written** | The author, on that node | `color="#B5562B"` on a button; `font-size=20`; `buttonStyle="plain"` |
| **Unsaid presentation** | The platform | text colour, tint, body size, heading style, control style, press feedback, separators, back navigation, sheet surfaces, keyboard behaviour, focus rings, menus |
| **Unsaid layout and names** | CSS | `display: block`, `flex-direction: row`, `flex-shrink: 1`, `box-sizing: content-box`; property names (`object-fit`, not `resizeMode`) |

Layout stays CSS because a person cannot perceive a layout default, only its result, and the result is the author's. Names stay CSS because names are what the author writes; where a common reset differs from the raw default, its behaviour is a familiar path too (LLP 1104 D4). Everything a person can see or feel that the author did not write is the platform's.

**Inherited is unsaid.** A `color` that the author set on the page and that a button only inherits is not the button's colour: the bar item keeps UIKit's tint. A value counts as written on a node when its row carries the bit that says its author wrote it there (LLP 1115.000 D2): an attribute of the node or a row of its class, including a platform colour and a value equal to its parent's. An inherited value has no row on the child, and so no bit. A row the compiler implied (a sheet's, a heading's, a tag's own) is set and not written. A host never guesses this from the value; "written when it differs from what the node would inherit" misreads a value the author set equal to its parent's.

## 3. Mechanism

A default may **name a role** that each host resolves (LLP 1095): `text_color` is `CanvasText`, which is `labelColor` on iOS, `textColor` on macOS and the browser's own on the web. This principle uses that one mechanism throughout.

- **Colours.** Every presentation colour default is a role, never a literal: the page background (`-exact-background`, which is `systemBackground` or `windowBackgroundColor`; `Canvas` is a document's white and is not what an unset page shows), separators (`-exact-separator`), links (`LinkText`) and tint (`AccentColor`). A block `link` of text whose colour is unsaid takes the link role on every host: the tint on iOS, `linkColor` on the Mac and the accent on the web, where every link also shows the pointing hand. A link that holds a row or a column, or that is given a `role` or a `buttonStyle`, is the author's row or button and inherits.
- **Type.** The root font size is the platform's body size: Dynamic Type's body on iOS (17 at the default size), `NSFont.systemFontSize` on macOS (13), the device conversion of 16 sp on Android, and 16 on the web. Headings resolve to the platform's text styles by level (D3).
- **Behaviour.** A host may resolve an `auto` CSS value to the platform's behaviour where CSS's would be a tell: press feedback, keyboard dismissal, scroll-to-top, back navigation.
- **The web.** The web's platform answer is a carefully built web app's. Roles resolve to a designed default look that a web developer would not notice as unstyled, because the browser's bare button, checkbox, plain header and bordered dialog are tells on the web (LLP 1116 D1).

## 4. What it costs

Parity with Chrome holds for **layout given the same inputs**, not for every pixel. An Apple build whose root font size is 17 lays out differently from a web build at 16, as a native app would. Conformance tests compare layout at a pinned root size, never presentation defaults. The compatibility id moves when the schema changes (LLP 1030 D3a).

## 5. Decisions

- **D1. The precedence and the test** of the Summary are binding.
- **D2. Unset backgrounds are the platform's.** The window or viewport, the launch view and sheet surfaces fall back to `systemBackground` on iOS and `windowBackgroundColor` on macOS, never a fixed white, which is white text on white in dark mode.
  - **Sheets on iOS.** A sheet's surface is its route's own background where the route has one: a sheet whose scroller is a grouped list is on the grouped background, as a hand-built grouped sheet is. A route with none, below its sheet's large detent, leaves the sheet clear so that UIKit draws its glass, as iOS 26 and later draw a hand-built sheet. An authored `transparent` is clear at every detent.
  - **The web's canvas.** The page's canvas is the first root's opaque background, as the native hosts paint their window. A browser paints the `html` element's background behind an iPhone's status bar, in the overscroll and past a short page, and CSS's own propagation rule (CSS Backgrounds 3 §2.11.1) does not reach a root node that sits inside the app's root element, so the shell sets it. A translucent root background, or none, leaves the platform's. A route's own background covers only its route.
- **D3. Type is the platform's.** The root font size is the platform's body size (§3). Headings (`role="heading"`, `h1` to `h6`) get the platform's text styles by level: level 1 is `title1`, level 2 and an unset level `title2`, level 3 `title3`, level 4 and deeper `headline`. Any authored `font-size` or `font-weight` overrides them. The kernel resolves a named `font-size` such as `-exact-title1` before measurement. Dynamic Type uses each style’s ramp at the body size. On Android, a plan that names text styles needs the device conversion of each distinct Material font size and line height in sp. The window supplies both because scaling is nonlinear. A change to either can reflow text even when the 16 sp body stays the same. Bold Text is honoured.
- **D4. Inherited colours never tint controls.** Alerts, spinners, tab selection, swipe actions and bar items take the platform's tint unless the control's own `color` or `accent-color` is set.
- **D5. Back is always there.** A pushed route without an authored back control still gets the system's back button, the edge swipe and a sheet's swipe-down. The host pops and reports it as `history.back()` would. An adjacent Back still presses its authored control.
- **D6. Confirmations are the platform's alert.** One function in the kernel computes the shape, and lowering and each host read it.
  - **The shape.** Text, one cancel and at most three buttons is an alert: `UIAlertController(.alert)` on iOS, `NSAlert` on the Mac, with the title from the `aria-label` or else the first line, and the message from the remainder. A chooser with a cancel is an action sheet on iOS. A shape with no cancel stays a popover, which a tap outside dismisses.
  - **An alert has no outside,** on every host. A `dialog` of the alert's shape implies `closedby="closerequest"`, so the web's and Android's are not dismissed by a tap outside either. An author's `closedby="any"` is the platform's dismissible form: an action sheet or popover on iOS, a light-dismiss dialog on the web, a Material dialog cancelled by a touch outside on Android.
  - **A prompt is the alert with a text field.** One `input` row of an alert-shaped `alertdialog` is `UIAlertController`'s text field on iOS, `NSAlert`'s accessory field on the Mac, and the `dialog`'s field on a line of its own on the web. Lowering refuses a field in any other shape.
  - **Return,** on every host: the field's key handlers run first. A field with a `submit` then commits and runs it, and that is all. Any other field commits and presses the first action that is not destructive, and does nothing while that action is disabled.
  - **The preferred action.** An alert has no preferred action unless its author gave one, because a hand-built alert draws no action filled. The preferred action is the alert's one `buttonStyle="filled"` action that is not destructive; on a prompt, only when that is the action Return presses, so the emphasised action and Return's are always one.
  - **Public API only.** Shipped code uses no private platform API. On iOS a prompt's keys are heard by a gesture recognizer on UIKit's own field and refused through the field's delegate. Two differences from the web follow: a prevented hardware key's other defaults still happen, and Backspace with a selection, at the start of the text or in an empty field dispatches no `key`.
- **D7. Docs say less.** The agent guide, `exact new` and the recipe apps omit colours, fonts and control metrics; where a colour is needed they name a role. A short starter guide is the only required reading. A website (pages served to a browser) has a starter guide of its own in place of the app's, since most of an app's guide is about bars, sheets and native hosts.
- **D8. Each platform's own conventions are in scope on the same test:** the Mac's Help and Edit menus, frame autosave, UI labels that cannot be selected, `NSSearchField`; Windows's IME and accessibility.
- **D9. The developer menu is the one exception.** A release iOS build keeps it by default, as a shipped web page keeps its browser's developer tools: the build's information and release notes are worth more to the people testing it than the gesture costs anyone else. `EXACT_DEV_MENU=0`, set when building or when launching, removes it. A release Mac build ships its Develop menu hidden, since there it is a menu-bar item every person sees and its chords take ⌘R and ⌘D; a user default shows it unless the build removed it. The menu holds one Frame Health row (LLP 1079.000), whose card starts hidden and does no recurring work at idle.
- **D10. A per-control choice passes a composition test for its containing surface.** On Android, Linux and Windows each host chooses per control between the platform's control and Exact's painted one, by this document's test, and records the choice in a table with the reason and the measurement (LLP 1177 D6). A control is never alone on its surface. Focus, text composition, clipping, stacking, accessibility and gesture ownership all cross control boundaries, and a person notices a seam between two controls as readily as a fault in one. So a row is accepted only when the surface that contains the control passes the following, with the control realised that way and its neighbours as they will ship:
  - **Focus.** Tab, the arrow keys and directional focus move through platform and painted controls in one order, with the platform's focus indication on both, and focus returns to the right control when a popover or a dialog closes (LLP 1172.015 E11).
  - **Text composition.** An IME's marked text, its candidate window and the selection handles stay with their field while the painted content around it scrolls, clips or animates.
  - **Clipping.** A platform control is clipped by the same scrollers, rounded corners and sheets that clip its painted neighbours.
  - **Stacking.** Painted content that should cover a platform control (a popover, a menu, a scrim, a sticky header) covers it, and a platform control that should cover painted content does.
  - **Accessibility.** A screen reader walks one tree, in one order, with one set of groups. A platform control is not an island read before or after the painted elements.
  - **Gesture ownership.** A contact that begins on either kind of control goes to the owner a hand-built screen would give it: a scroller's pan, a swipe row, a back gesture, a drag.

  A choice that passes this document's test for the control alone and fails here is a tell, and its row is not accepted. Controls that cooperate (a radio group, a segmented control, a toolbar's items, a menu and its rows, the fields of one form) are tested as a group, and a group may need one realisation to pass. *Reason:* the cost of mixing realisations is at the boundaries, which a comparison of one control with its hand-built counterpart does not see. The test joins each host's table at exact3's M3, when those hosts are built (LLP 1177 §5).

## How we know

- **The reference.** Each control and chrome surface is compared with its hand-built counterpart on the same OS version, in both colour schemes, right to left and with Bold Text (LLP 1172.001 E9, E11).
- **A lint for literals.** In exact2 the recipe app (Shelf) is held by a lint, `scripts/no-tells.mjs`, that refuses literal colours and font sizes where a role or a text style exists.
- **Layout.** Conformance against Chrome at a pinned root size (§4).
- **In exact3.** The fidelity cases of this principle are the oracle for the adapters, which are written fresh with exact2's `ExactKit` as their catalogue (LLP 1177 §3).
- **D10.** Each row of a host's control table records the surface it was tested in and the six results.
