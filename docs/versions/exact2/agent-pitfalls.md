# Pitfalls when writing Exact apps

**Adding an entry:** only a pitfall you hit and reproduced on current `main`, written
as symptom → cause → what to do, with where it was found. Delete the entry in the
change that fixes the footgun, or that makes the compiler, runtime or driver
diagnose it. **Candidate diagnostic** marks one that could become a check cheaply.

> **Lookup reference: start at [Start here](start-here.md).** It names the pitfalls
> that cost agents the most, and its [recipes](recipes/) avoid the rest. Search this list by symptom (`grep -n`) when
> something compiles and misbehaves; don't read it front to back.

This list holds what the [agent guide](contract-for-agents.md)'s rules don't make obvious.

## Component calculations

- **A child derive caches per instance, lazily on first read.** Like a root
  derive, it evaluates at most once per change of what it reads and gets its
  own evaluation budget (both in views and in the component's actions). Because
  it evaluates lazily on read rather than during settlement, a failing child
  derive in a view binding unsets only that binding (and in an action refuses
  that action), whereas a root derive's failure refuses the commit. Computed
  prop arguments remain uncached at-read thunks.

## Layout

- **A video placed with `inset=0` does not fill its box.** An absolutely
  positioned `video` with `inset=0` and no `width` or `height` is 300×150 until
  its metadata arrives, then the stream's natural size, and an adaptive stream's
  picture grows and shrinks with each rendition. Cause: CSS sizes a replaced
  element whose width and height are auto by its natural size, and opposing
  insets do not stretch it (CSS 2.1 §10.3.8, §10.6.5; an `image` likewise).
  Chrome and iOS agree. Fix: `width="100%" height="100%"` with `object-fit`.
  **Candidate diagnostic** (an absolutely positioned `video` or `image` with
  opposing insets and an auto size on that axis). (expo/exact#648, web and iOS
  simulator, 2026-11-15.)

- **Inline runs with nothing between them never wrap apart.** Chips written as
  adjacent runs (`text "one" padding="4px 8px" margin-right=6`, then `text
  "two" …`) stay on one line and run off the edge. Cause: CSS breaks a line
  only at a soft wrap opportunity, and two inline boxes with no white space
  between them have none (CSS Text 3 §5), so the runs are one word; the web
  does the same, and the margins still apply. Fix: a `text " "` run between
  each pair. (expo/exact#649, web and iOS simulator, 2026-11-15.)

- **A search field pushes a header button off a phone.** Under `--chrome agent`,
  the authored header lays out in the page. A search field with no width constraint
  can keep its intrinsic width even when the heading has `flex=1`. Give the field
  `flex=1 min-width=0` so it takes the space left by the heading and buttons.
  (Agents, 402-point iOS simulator, 2026-11-12.)

- **Safari drops a declaration that names a viewport segment, its fallback included.** Safari on
  iOS 27.1 parses no `env()` with indices, so `width="env(viewport-segment-width 1 0, 100%)"` leaves
  the width `auto`. Nor does it tell a page about the hinge: on an iPhone Duo the posture, the
  segments and the window's size are the same at 180° and 90°. Fix: write a segment only where `exactViewport()`
  reports two, as the [foldables recipe](recipes/foldables.md) does. (A page in Safari on an iPhone
  Duo simulator, 2026-11-24.)
- **A layout-region inset is not a page gutter.** The web gives no
  `var(--exact-readable-content-corners-inset-left)` or its right-edge equivalent, so a reading
  without a fallback is invalid there. Give reading content ordinary padding inside the safe region, and bound a full-width
  field with `box-sizing="border-box"`: its native padding and border otherwise
  extend beyond the authored width. (Duo Lab, 2026-11-04.)

- **`gap`, `row-gap` and `column-gap` accept numeric lengths, not `calc()` or `env()`.**
  The compiler rejects a segment-based gap with `lower-attr-value: expected
  nonnegative number`. Place the panes either side of the hinge by segment edges, in a
  container aligned with the viewport. Global segment lengths used as flex bases shrink across
  the hinge if a header or footer reduces the container's space. Put that chrome
  inside a pane, and end a bottom pane at `bottom: 0`. For side-by-side
  panes, automatic left/right insets with flex start/end alignment preserve
  reading order; fixed width plus both physical insets overconstrains RTL.
  Keep the same pane instances while their positions change. (Duo Lab, 2026-11-05.)

- **In the web build, a view that leaves with an exit animation can jump as it starts
  to fade.** Symptom: the leaving view starts its exit higher or lower than it was,
  when the same action also changes its parent's layout, such as a top padding that is
  there only while the view shows. iOS and macOS keep it in place. Cause: the web
  build (the JS target) reads a leaving view's box during its page update, after it
  has already applied the action's other changes; iOS and macOS read it before any
  change (LLP 1063, "Known gaps"). What to
  do: give the space to the leaving view instead of its parent, for example a
  `margin-top` on a banner in place of a column's `padding-top` that follows whether a
  banner shows, so the action that removes the view does not also change its
  parent's layout. (A vehicle app's offline banner, 2026-10-30.)

- **A collapsing sidebar's children or neighbours jump under `-exact-layout-transition`.**
  Symptom: putting `-exact-layout-transition` on a box whose `width` changes animates that
  box's surface, while children whose own place inside it changes and the pane beside it
  snap on the first frame. Cause: Exact lays out once at the final geometry and animates
  each box that carries `-exact-layout-transition` from its old frame to its new one
  relative to its parent; children ride with a moving parent, and a child or neighbour
  whose own place or size changes snaps unless it carries the row too (LLP 1063 D6). Fix:
  share one `style` holding `-exact-layout-transition` across the resizing box, any child
  whose place inside it changes, and any neighbour whose place or size shifts, with
  `overflow="hidden"` on the collapsing box to clip fading labels. A native `button`
  carrying the row animates only its centre, taking its new size at once, and text still
  takes its final line breaks in the first frame. (#3618, web in Chromium, 2026-12-06.)

- **An unknown-size image stays blank after disclosure.** On Windows, an auto-height
  wrapper around a percentage-width image can leave the image at zero height before
  decoding. The lazy loader then sees no visible area to load. Give the image a fallback
  ratio, such as `aspect-ratio="auto 16 / 9"`: it reserves space until the image's
  natural ratio arrives. (Excord image spoilers, 2026-10-24.)

- **`link "Title" href="/item"` is refused as zero-sized.** Only a `button`'s
  positional title becomes a text child; a `link` needs explicit children. Write:

  ```contract
  link href="/item"
    text "Title"
  ```

  (Web split metadata fixtures, `lower-zero-size`, 2026-10-14.)

- **A Mac menu command can leave a focus ring behind a page.** `-exact-menu="about"`
  adds a menu item and keeps the page button. For a Mac-only command, use
  `aria-label` for the title and `tabindex=-1` to skip the button when tabbing.
  Give the empty button one pixel in each dimension to pass the first-frame
  size check. Absolute positioning keeps it out of flow and `pointer-events="none"`
  passes clicks through. See the
  [binary updates recipe](recipes/mac-binary-updates.md).

- **`bake-zero-size` skips a zero-area button that no person can reach at the first frame:**
  a button is exempt if it or an ancestor is `display="none"`, a closed `dialog`, or `inert`,
  or if its computed `visibility` is not `visible` (`aria-hidden`, `pointer-events="none"`, and
  `disabled` do not exempt it).

- **A computed px `width` beside text in a role does not grow with Dynamic Type.** The
  compiler warns `lower-text-px-width` of a literal px width around text that scales with
  the person's text size; of a computed one (`width=(narrow ? 48 : 60)`) it says nothing,
  and at accessibility sizes the text runs past it. Fix: the width in `rem`
  (`width="3rem"`), a grid of `auto` tracks, or `flex-wrap="wrap"` on the row. (Bake-off
  round 13, weather; LLP 1116.011 D2.4.)

- **A border on one cell of a grid of `flex=1` cells pushes its column out of line.**
  A border adds to a box's outer size (CSS's `content-box`, and `border-box` too: a
  `flex-basis` of 0 is never smaller than the border), so a calendar's today with
  `border-width=(isToday ? 2 : 0)` is wider and taller than its neighbours and
  the days after it sit off the columns above. Fix: give every cell the border and vary
  its colour, `border="2px solid" border-color=(isToday ? "-exact-label" : "transparent")`.
  (Bake-off round 28, mood journal: 50.9 points against 47.4 on iOS; Chrome alike, with
  `border-box` too.)

- **A column with `width="100%"` inside a dialog stays narrow in an iOS sheet.**
  The dialog has `fit-content` width, as in HTML, so the child's percentage resolves
  against that dialog's width. Put `width="100%" box-sizing="border-box"` on
  the `dialog` itself to fill the sheet between its side insets. Verified on an
  iPhone 17 Pro simulator, iOS 27.0 (#845).

- **An `alertdialog` button with `press=action` and `commandfor`/`command="close"` stays open when `action` disables it.**
  Symptom: tapping Save clears the prompt input (`draft = ""`), `disabled=(draft == "")` turns
  true, and the alert never closes. Cause: HTML runs the button's click handler before its
  invoker command and skips `command="close"` when the button is now disabled, and Exact's
  native hosts follow HTML (LLP 1115). Fix: call `close("id")` inside the action (without
  `commandfor`/`command="close"`), or clear `draft` in the mutation's `then` or the dialog's
  `close` handler. (Feedback `b39da82a`, web and native hosts, 2026-11-19.)

- **A dialog's `::backdrop` refuses `opacity`.** Symptom: writing `opacity=0.5` inside a
  `dialog`'s `::backdrop` block fails with `lower-unknown-attr`. Cause: the colour's alpha is
  the backdrop's opacity (LLP 1035.001 D11). Fix: write the alpha in `::backdrop`'s
  `background-color` (for example `rgba(0, 0, 0, 0.4)`). For a blurred backdrop, write
  `backdrop-filter` in the same block (`contract vocab ::backdrop`). (#3622, web in Chromium,
  2026-12-06.)

- **A root with `min-height="100%"` and `overflow-y="auto"` does not scroll itself.**
  `min-height` lets the box grow with its in-flow content (CSS), so it has nothing to
  scroll and the document scrolls instead: on the web a screenshot shows only the first
  screen, and on iOS a builder found the results stuck below the keyboard (a finger can
  be caught by the root's own scroll view, which has no range). Fix: `height="100%"`
  with `overflow-y="auto"`, or a `column height="100%"` holding a `scroll` with `flex=1
  min-height=0`. (Authoring bench, LLP 1087, r33 t1-tip and ios25 t1-tip, 2026-10-06.)

- **A checkbox, a radio or a range touches the text beside it.** Cause: a control
  has no margin of its own on any host (LLP 1115.000 D10.1): the few pixels a
  browser's own sheet puts around them are reset, as every common reset does, so
  the page and the native control are laid out alike. Fix: `gap` on the row
  (`row align-items="center" gap=8`), which a grouped `list`'s rows already have.
  (Wave 2 of LLP 1115.000, a scratch page on the web, the Mac and iOS, 2026-10-11.)

- **Padding on a checkbox or switch does not add space.** Cause: Chrome ignores
  padding on a checkbox or switch with native appearance, and Exact matches it
  under the default `appearance="auto"`. Fix: use `margin` or a padded wrapper
  for spacing while keeping the native face. `appearance="none"` preserves
  authored padding but opts out of that face. Reproduced in the kernel's
  [form-control tests](../kernel/tests/it/browser_controls.rs), 2026-10-17.

- **A label beside a `range` or a `progress value=` wraps onto two lines, and the
  control is wide.** Cause: both are `width: 100%` unless you say otherwise (LLP
  1115.000 D10.2), and in a `row` that is the control's flex basis: the row
  overflows by the label's width and CSS shrinks both children, the label down
  to its longest word ("Screen brightness", 164 points, became 116 beside a
  range in a 400-point row). Fix: `flex=1 min-width=0` on the control, which
  then takes what the label leaves; or a `width`. In a `column` or a plain box
  nothing is needed. **Candidate diagnostic:** a `range` or a determinate
  `progress` with no `width` or `flex` beside a `text` in a `row`. (Wave 2 of
  LLP 1115.000, Chrome 154 and the kernel alike, 2026-10-11.)

- **A `\n` in a text runs its two lines together.** ``text `${ref}\nResults rounded.` ``
  showed one line on the web and in an iOS grouped footer. Cause: `white-space:
  normal` (CSS's default) collapses a line feed to a space, as a `<div>` does. Fix:
  `white-space="pre-line"` on the text, which every host then draws as two lines
  (a grouped list's footer and cells included), or two `text`s. **Candidate
  diagnostic:** a literal `\n` in a text whose `white-space` collapses it.
  (Bake-off round 6, unit-converter; LLP 1116.004 D2, 2026-10-11.)

- **A `text` with `line-height` whose child runs all change the font can be taller than its
  runs.** A code line with `line-height=1.5714` whose child runs set a 14 pt monospace
  font measured 23 pt high on iOS instead of 22 pt beside a line-number column. Cause:
  CSS's line-box strut comes from the block `text`'s own font (the inherited 17 pt body
  font) and keeps every line box at least as tall as that strut (CSS Inline 3 §3). Fix:
  set the same `font-family` and `font-size` on the parent `text` itself, not only on its
  child runs. (expo/exact#1937, iOS, 2026-11-26.)

- **Code blocks rendered as one `text` per line copy with blank lines between lines.**
  Cause: each `text` is a separate paragraph block, so multi-paragraph copy joins separate
  `text` blocks with `\n\n` on macOS and iOS (matching HTML `<p>` copy semantics). Fix:
  put a code block's lines in one `text` with `white-space="pre"` (using inline runs for
  syntax highlighting) so line breaks inside the block copy as single `\n`.
  (expo/exact#1937, iOS and macOS, 2026-11-26.)

- **A ported `clamp(inset, 15, 60)` never stops at 60.** Cause: React Native
  code's `clamp(value, min, max)` (lodash's order) is not CSS's `clamp(MIN, VAL,
  MAX)`, which is `max(MIN, min(VAL, MAX))`: `clamp(env(safe-area-inset-bottom),
  15px, 60px)` is the inset whenever it passes 15. Fix: `clamp(15px,
  env(safe-area-inset-bottom), 60px)`. (Bluesky clone's bottom bar, the kernel
  test that caught it, 2026-10-07.)

- **An image tile grows to its picture's size.** An album tile in a flex row became
  900×1200 pt. Cause: a flex item's automatic minimum is its content size (CSS), and
  an image's content size is its intrinsic size. Fix: give the image or its flex
  parent `min-height=0` (`min-width=0` across a row), or position it absolutely in
  a sized box. (Signal Clone DIARY, build 7.)
- **A sheet's form does not scroll, and `tap <scroll> drag 0 -400` moves nothing.** The
  sheet's root `column flex=1` grew to its form (1315 pt), as a browser's would, and the
  `scroll flex=1` inside with it. Cause: CSS `min-height: auto` on the column. Fix:
  `min-height=0` on the column, as `lower-scroll-grows` says; `layout <scroll>` shows the
  height. A UIKit sheet sizes nothing for you here. (euxy port 14, FRICTION 9.)
- **`color-scheme="light dark"` is refused.** Contract accepts only `light` or
  `dark` to fix a subtree's scheme. Leave it unsaid to follow the surrounding
  scheme; put `color-scheme="dark"` on a media viewer itself, not its shared
  page wrapper.
- **In dark mode the navigation title and status bar turn white on a light page.**
  Cause: the app paints a fixed light background (`background-color="#FAF7F2"`)
  while the system is dark, so UIKit's bars and the platform's colours go dark
  around it. Fix: leave the background unsaid (the platform's, LLP 1115), or, for a
  deliberately light-only design, write `color-scheme="light"` on the root, which
  holds the whole app in light as `overrideUserInterfaceStyle` does. (Shelf port,
  2026-10-09.)
- **A menu opens white on a dark page.** Cause: `scheme=fixed` tokens colour the
  boxes they are written on, but the app's scheme is still the device's, so the
  platform's menus, sheets, alerts and pickers stay light. Fix: an always-dark design
  writes `color-scheme="dark"` on the root, which every host's surfaces take, or says
  `"userInterfaceStyle": "dark"` in `app.json`, which Android, Linux and Windows do not
  read; a menu in the brand's colours writes `background-color` and `color` on its
  `popover` column, which the web draws and its rows take. (#552, 2026-11-14; #1469.)

- **A custom property cannot hold a colour, and a colour row cannot read one.** Symptom:
  declaring `--button-bg="red"` or reading `background-color="var(--button-bg)"` is refused
  (`lower-attr-value`) when trying to vary colours across variants of one `style`. Cause: a
  node's custom property (`--name`) holds one length only, read by length rows; a colour
  that differs by subtree is a design token, not a runtime custom property (LLP 1123 D5).
  Fix: declare an axis in `app.forma` (for example `variant = primary | danger | quiet`),
  vary the colour tokens with `when variant=...:`, read those tokens from one `style`
  (including inside `:hover`), and pin the subtree's variant on the element with
  `-exact-mode="variant=danger"`. (#3620, web in Chromium, 2026-12-06.)

- **The app is wider than the window, and its tests still pass.** A box with
  `width="100%"` and padding is wider than its parent by the padding (`content-box`, as
  in CSS without a reset), and an `expect` never sees it. The compiler warns
  (`lower-width-padding`) when the width and the padding are literal; a computed width or
  padding, and `height="100%"` with padding, it does not. Fix: `box-sizing="border-box"`
  on the box, or drop `width`: a box in a block or a `column` already fills the width.
  A native `input` with `width="100%"` (including an `opacity=0` overlay placed with
  `position="absolute" inset=0 width="100%"`) adds its platform chrome outside that
  width (`content-box`, LLP 1104 D5: 32 dp across on Android/Material, 26 px on neutral
  web and Linux); add `box-sizing="border-box"`, add `appearance="none"`, or omit
  `width="100%"` so `inset=0` bounds the border box.
  On iOS the host pads a route's root clear of the iPhone Duo's side strip and of a
  split's list beside its detail (LLP 1123 D3, LLP 1127 D9), so a route's root with
  `width="100%"` runs past the screen by that much: place it with `position="absolute"
  inset=0`, as the patterns' routes are. Look at a screenshot on each host.
  (Fresh-agent README trial, 2026-10-04.)

- **A list of buttons is ragged: each is only as wide as its text.** A `button`
  directly in a `scroll` or another block container shrinks to fit, so a row's
  `flex-grow` title never grows and its trailing columns sit right after it.
  Cause: a button is a block that shrinks to fit (HTML's is `inline-block`); only a
  flex item, or one given a width, fills its line. Fix: `width="100%"` on the button,
  or put the rows in a `column`. (The LLP terminal reader's document tree, 2026-10-08.)

- **A raised `z-index` leaves a dragged card under the next column.** A card at
  `position="relative" z-index=10`, dragged over a neighbouring column, paints
  beneath it. Cause: `z-index` orders siblings, not a whole stacking context as in
  CSS (a declared deviation, LLP 1001 "`z-index`
  orders siblings"), and on the web a box that follows a positioned or stacked box
  becomes a paint group (`isolation: isolate`). A child cannot rise above its
  parent's later siblings. Fix: raise the ancestor that is a sibling of the others
  (the card's column, while it holds the dragged card), or draw the dragged card in
  an overlay at the board level. For cards between lists, a `reorderGroup` on the
  lists has the host draw the card in its top layer instead (LLP
  1094). (Authoring bench, LLP 1087,
  t4-kanban: two builders, 5 and 10 minutes, 2026-10-04.) A chess board's drag ghost
  is the same: a ghost inside the square it left stays under the squares after it;
  draw it as a later sibling of the squares, positioned in the board (chess diary #5).

- **The content of an overlay vanishes behind its own background.** Cause: a
  background box with `position="absolute"` (a dimmer, a gradient) paints
  over every later sibling that is not positioned, as CSS orders it. Before
  LLP 1083.000 the Apple hosts painted in tree order and hid this. Fix: give
  the content `position="relative"`, or give the background `z-index=-1`
  inside a parent that stacks. (Signal Clone's call screen, build 16.)

- **A conditional `none` drops the class's value too.** `header class=Head
  padding-top=(bar ? none : "12px")` was meant to keep `Head`'s padding where `bar`
  is true; there the header had neither, and the web host's own bar padding (6 px
  above and below) came back. Cause: an attribute on the element replaces the
  class's value for that property in both branches, and `none` then sets nothing.
  Fix: give both branches a value, or choose between two elements, each with its own
  class, under `if`. (Duo Lab's Panes bar, web, 2026-12-01.)

- **An overlay with `inset=0` covers the screen, not the row it is in.** A lit bar or a
  ring written as in React Native, `position="absolute" inset=0` inside a row, covers
  its nearest positioned ancestor (a route, or the screen when there is none) and
  paints over every row around it. Cause: a bare box is `position: static`, as in CSS;
  React Native makes every view a containing block. Fix: give the parent it should
  cover `position="relative"`. The compiler cannot tell this from an overlay meant to
  cover the route (a scrim, a route over the root), so nothing warns. (The euxy port's
  lane overlays and JAM ring, 2026-10-15.)

- **`flex=0` collapses a column that has a `width`.** A side column written
  `width=400 flex=0 min-width=0` in a 1,100 px row laid out 0 px wide, and the
  pane beside it covered its search field. Cause: `flex: 0` is CSS's `0 1 0%`:
  the basis is `0%`, not the width, and the item shrinks (`flex=<n>` is always
  `<n> 1 0%`; `contract vocab flex`). Fix: `flex="none"` (`0 0 auto`: the width
  is the size), or no `flex` and `flex-shrink=0`. (Stocks DIARY, about 15
  minutes; reproduced on the web and macOS, 2026-10-04.)

- **A package view with `height=44` can shrink to zero in a crowded column.**
  CSS's default `flex-shrink: 1` lets an overfull fixed-height column compress
  its children, and `min-height: auto` holds a box only at its content's size:
  a native leaf such as `exact-sign-in-button` has none, so it goes to 0, as an
  empty `<div>` does on the web. Put the content in an auto-height column
  inside a viewport-sized `scroll`, or give the leaf `flex-shrink=0`.
  (Auth Fixture's provider buttons, iOS simulator, 2026-11-12.)

- **A one-edge border draws a frame, and a drawer closed to `height=0` stays open
  a few pixels.** `border-top-width=1 border-style="solid"` on a 60 × 20 box drew a
  1 px top and 3 px sides and bottom (66 × 24); with `box-sizing="border-box"` and
  `height=0` the box was 4 px tall. Cause: `border-style` sets all four sides (CSS),
  and a side whose width is unsaid keeps CSS's initial `medium`, 3 px. Fix: say the
  one side: `border-top="1px solid"` (the side's shorthand), or
  `border-top-width=1 border-top-style="solid"`. (T3 Code clone's terminal drawer,
  whose panes lost 6 px to side borders, 2026-10-06; reproduced on the web and
  macOS, 2026-10-12.)

- **A button in a table's numeric column stays at the cell's start.** A sort button in a
  `th text-align="end"` sat at the left of its column while the numbers under it lined up
  at the right. Cause: a bare node is `display: block`, a `button` too, where HTML's
  `<button>` is `inline-block`; `text-align` places inline content, not a block. Fix:
  `margin-left="auto"` on the button, as a block's auto margin places it. (The `site`
  pattern's sortable table, LLP 1153 D8; reproduced on the web, 2026-10-30.)

- **Text stacked under a title sits higher than in a SwiftUI original.** In the
  Landmarks port on iOS, the description under a 28-point bold title started 3 points
  higher than in Apple's SwiftUI sample. Two causes, measured on the simulator. First,
  the sample's `VStack` with no `spacing` puts SwiftUI's default distance between the
  two texts, 2 points for this pair, where a Contract `column` has no `gap`: write it
  (`gap=2`). Second, 1 point remains, from the text boxes. Exact lays author text out
  in the web's line box for the system font, as Chrome's `system-ui` does
  (`CSSLineBox`: the face's ascent and descent, 1980 and 432 per 2048 units, each
  rounded to a point), so the title's box is 33 points with 6 below the baseline.
  SwiftUI sizes a `Text` frame from UIKit's font metrics (ascender 26.66, descender
  6.75, line height 33.41) and rounds it up to the device pixel: 33.67 points, about 7
  below the baseline. The glyphs sit in the same place; only the boxes differ, so text
  stacked under text sits that much higher. Exact keeps the web's line box, the layout
  model every host shares. When a port must match its original to the pixel, compare
  glyph positions on both (a screenshot's rows of ink) and add the difference under the
  title, as the React Native entry below does with `-exact-hairline`.
- **A line drawn as a filled box `-exact-hairline` thick can vanish.** In Duo Lab a box
  `-exact-hairline` wide with a `background-color`, placed at 475.5 points on the iPhone
  Duo (3x), drew nothing. Cause: `PixelGrid.place` (`PixelGridIOS.swift`) places the box
  the iOS host draws between its two edges, each taken to 1/64 of a point and rounded to a
  device pixel on its own, and 475.5 and 475.83 both round to pixel 1427, so its drawn
  rectangle had no width; at other offsets the same box can span two device pixels. Safari
  on the iPhone Duo (iOS 27.1 at 3x) drew the same box at the same place as nothing, as
  the iOS host does (the header of `PixelGridIOS.swift` says why it keeps the zero). Where
  a positive length's snapped size is zero, Chromium's `SnapSizeToPixel` keeps it one
  layout pixel long when, quantized to units of 1/64 layout pixel, it is more than four of
  them. The Apple hosts round a positive border width down to whole device pixels, at
  least one. In Safari on the iPhone Duo simulator (iOS 27.1 at 3x), Duo Lab's Fold detail
  at 475.5 showed no left border, and on test pages a left or top border thinner than
  about two thirds of a point drew no pixel on a box starting half a point in and one at
  whole, quarter and three-quarter points, while a right or bottom one drew at all four
  offsets tested: whole, quarter, half and three-quarter points. Fix: draw a line as a
  right or bottom border (`border-right="-exact-hairline solid -exact-separator"` or
  `border-bottom`; a line standing alone is a box `width="1px"` with `border-right` or
  `height="1px"` with `border-bottom`, the other dimension spanning the seam, with
  `box-sizing="border-box"`, placed just before the edge it marks, and given
  `role="separator"` where it replaces an `hr`). An `hr` is a top border on the web, so it
  may vanish there the same way where it starts half a point down.
- **A row that reads a layout region through `var()` with no fallback loses its value on the web.**
  `padding-left="max(calc(var(--exact-safe-area-corners-inset-left) + 16px), 20px)"` compiles,
  and in a browser the box has no left padding at all. Cause: `var(--exact-<region>-inset-*)` is a
  box's own observation (LLP 1123 D10), which the web leaves unavailable (D17). An unavailable value
  takes its fallback, and with none the whole declaration is invalid. Fix: give each read a fallback,
  `var(--exact-safe-area-corners-inset-left, var(--exact-safe-area-inset-left))`, which the web reads as
  its safe area. A segment is the same: read `env(viewport-segment-width 1 0)` only where
  `exactViewport()` reports two, as the [foldables recipe](recipes/foldables.md) does. In an app
  that ships the web, the build warns for each such read and names a fallback to write
  (`lower-web-unavailable-read`). (Duo Lab's `ReadingBody` in Chromium, 2026-12-02.)

## Lists and scrolling

- **On the web, a route scrolls the page only when it is its bar, its scroller and nothing else.** A route the
  window shows alone, or a split's detail beside its list, scrolls the document with the scroller its bar follows
  (the list stays pinned to the window and keeps its own scrolling), so the browser draws its scroll bar at
  the window's edge (on an iPhone Duo, outside the buttons Safari puts beside the page when closed or in Split
  View's right pane), Safari collapses its toolbars as the reader scrolls, and it shows HDR pictures, which it
  shows in standard range inside an inner scroller (LLP 1048.003 D4). That needs a route that fills the window
  and holds its `header`, any boxes between the header and the scroller (a filter or range bar, which stay under
  the bar), and one `scroll` that fills the rest. Any of these keeps the inner scroller, with its scroll bar inside
  Safari's buttons and pictures in standard range: a box below the scroller (a composer, a toolbar), a box placed
  absolutely in the route (place a floating control `position="fixed"` instead), a tab bar along the bottom, a
  written `scrollTop`, `scrollFollowEnd`, or a virtualized list. A `scroll` handler is fine: it hears the page's
  scrolls. None of the scroller styles tried brings HDR back: in Safari 27.3 on an iPhone Duo, `overflow-y: auto`,
  `dynamic-range-limit`, `isolation`, `contain: paint` and `will-change: scroll-position` on the scroller each left
  its pictures in standard range. Only a picture on a compositing layer of its own (`will-change: transform`, which
  Exact does not write) showed HDR. (UI Gallery and its `hdr-probe3.html`, 2026-11-30 and 2026-12-01.)
- **On the web, Safari colors its toolbar from the route's bar, not from `theme-color`.** Safari 26 and later ignore
  `theme-color`, and fill the strip under the toolbar with the background color of the one bar fixed across the
  window's top; nothing the page draws above the window's top shows there. A route that scrolls the page holds its
  `header` there, so an opaque header gives a toolbar of its color, in light and dark mode; write the header's
  `background-color` to choose it. In a split, the detail's bar colors the toolbar above both columns, so give the
  list's bar the same ground. A header with `backgroundMaterial` lets the page show through it and the toolbar
  alike. (UI Gallery on the iPhone Duo simulator, iOS 27.1, 2026-12-01.)
- **On the web, a bar fixed to the window's top that pads by the top safe-area inset jumps as Safari's toolbar
  collapses.** Where Safari's toolbar runs along the window's top, as on an open iPhone Duo, it collapses to a small
  field over the page as the reader scrolls, and reports a top inset only while collapsed: 31 points under
  `viewport-fit="cover"`, and 0 expanded. A fixed bar whose padding or height reads `env(safe-area-inset-top)` or
  `var(--exact-safe-area-inset-top)` grows by that much at once, partway through the toolbar's animation, and its
  content jumps. Leave the top inset out of such a bar and of what is placed below it (the content's top padding, a
  menu's top, `scroll-padding-top`): the collapsed field lies over the bar's middle, clear of its controls at either
  end. A route's own bar pads by its route's top inset unless its `header` says `padding` or `padding-top`. The
  sides and the bottom keep their insets. (The docs site on the iPhone Duo simulator, iOS 27.1, 2026-12-01.)

- Bind both `pinchrelease` and `wheel` on a grid that changes columns, and keep
  column buttons for hosts where `pinchrelease` is silent (Android, Web, desktop).
  iOS and iPadOS deliver `pinchrelease`; a Mac or browser trackpad delivers a
  Control-held `wheel`.

- **A long text on iOS or macOS loses its kerning, ligatures and right-to-left
  order.** A whole document in one `text` (an article, a long Markdown note) is
  one string to Core Text, and Core Text does not shape a string longer than a
  length it does not document: Arabic is unjoined and runs left to right, and
  Latin text is not kerned, so a line can break at another word. The length was
  10,240 UTF-16 units on iOS 27.1 and macOS 27.2, and can change in any release.
  Give each paragraph or block its own `text`, and never split inside a
  paragraph ([long text](recipes/long-text.md)). (Duo Lab, 2026-11-12.)
  **Candidate diagnostic:** `check` could name a text whose string is that long.

- **A frame's cell count is not its stretched layout width.** Giving the
  harness's animation rows a width of `animCols` cells changed fullscreen layout in
  a window narrower than the animation's minimum 20 cells. `width="100%"`
  preserved the stretched box, but adding it with `height="1lh"` did not reduce
  text measurement calls. Keep auto sizing unless the alternative is both
  behaviorally equivalent and measurably faster. Verified across animation
  frames and resizes, 2026-10-10.

- **A closed dialog still creates an eager `for`'s rows.** Hiding a dialog
  hides its presentation; an ordinary `for` still instantiates the children.
  For a large optional list, gate the rows with `if`, or use a supported
  `list virtualized=true` shape. The terminal now reports a closed dialog's
  virtual list with a zero viewport, releasing its row views while retaining
  its index and scroll position. The LLP tree initializes that index on first
  use. Keep the dialog itself mounted for the host command to address.
  Found and verified in the LLP terminal reader (2026-10-10).

- **An unchanged row style is evaluated on every animation tick.** Passing the
  whole row to a helper, such as `weight(run)`, makes the runner's dependency
  scan count every field of that row. A color change then reevaluates its font
  weight too. Pass the fields the helper uses (`weight(run.bold, run.dim)`)
  so the binding can skip unrelated changes. Found in the harness's matrix
  animation, 2026-10-10; LLP 1017.003 D6 describes the field mask.

- **`scale` takes x then y.** `scale="1 0.5"` keeps the width and halves the
  height. A single value applies to both axes. Rows, keyframes and transitions
  use the same factors; percentages work too (`scale="100% 50%"`).

- **A tap that changes one row of a long list takes ~80 ms on the web.** Cause: the
  mutation answers the whole list (10,000 rows), and on the JS target a Rust
  module's answer crosses into JS as a copy and every row is checked again. Fix:
  make the list's resource a window (LLP 1027.004: `feed(cursor)` answering at most
  200 rows, `reachstart`/`reachend` on the `list` moving the cursor) and give the
  mutation `refreshes feed`: 16–24 ms. A development build on the JS target says so
  in `logs` (`big answer: <resource or mutation> … carries N list rows`) once an
  answer's longest list passes 2,000 rows (`host/web-js/seam.js`). (Heavy-list
  bench against Dioxus, 2026-10-03.)
- **A bounded list hitches at its first window shift, or its first tap is slow.**
  Cause: a Rust data source that parses or builds its data on first use does it
  then; the first window is baked into the plan, so the first query is the first
  `reachend` (or tap), on the main thread mid-scroll (75 ms for a 7 MB JSON on the
  web). Fix: do that work in `DataSource::activate`, which runs after first pixel.
  (Heavy-list bench, 2026-10-04.)
- **A transcript or feed should open at its newest row.** Writing `scrollTop` to a
  huge number lands short on a virtualized list by the estimate error of the rows
  it has not built (84 pt with `estimated-item-height=52`). Fix:
  `scroll-start="end"` on the `list` (LLP 1010 §6.5), not a `scrollTop` write or a
  `scrollIntoView` after the first command. (Signal Clone, build 4.)
- **The app works hard at rest.** Cause: it commits state that shows on a timer
  (a clock's text written every 250 ms), so every tick changes a view and the host
  runs its whole post-apply pass (navigation, controls, menus, every scroller's
  position) four times a second; before `32805146` this also cut the reader's
  scrolling. A timer's or a scroll handler's commit whose writes show nowhere
  skips that pass; any other still runs it. Fix: write state
  only when it changes (a minute-resolution clock; poll fast only while something
  is in flight: `task poll when inFlight every(200, tick)`), and remove
  `scroll=` handlers left over from experiments: each runs an action per scroll
  frame. (Signal Clone, build 2.)
- **A gate reads state at commits.** A gated task (`task hide when toast != ""
  key=toastUntil`) is armed or dropped by the commit that changes its gate or
  key, never as the clock moves: so a gate cannot read `performanceNow()` (refused), and the
  `after`'s action runs at its deadline, `performanceNow()` equal to it under a test's or the
  agent's clock. An action that re-tests `performanceNow() > toastUntil` there does nothing
  and the toast stays up forever; clear it unconditionally. (LLP 1092 D8; ledger2 #1, chat F7.)
- **Counting ticks is not measuring time.** On a device a repeating task that missed ticks
  while the app was suspended or busy fires once, not once per missed tick, and its action
  observes the time it actually runs; only a test's or the agent's `clock +N` fires every
  tick. So `elapsed = elapsed + 16` per tick, or `ticks / 10` shown as seconds, falls behind.
  Fix: measure with `performanceNow()` (`elapsed = elapsed + (now - stepped)`, `stepped =
  now`; seconds as `floor(busyMs / 1000)`), and keep counters for what really counts
  deliveries, such as a spinner's frame.
- **An "on return" task also runs at every launch.** Cause: a gated task arms
  when its gate becomes true and at boot when it is already true (LLP 1092 D8),
  and the page is `visible` at launch: `task returned when page.visibilityState
  == "visible" key=page.visibilityState` with `change(onVisible)` runs `onVisible`
  once at launch and once after each return from the background. A gate follows a
  state; it is not an event. Fix: have the action skip its own first run (`if launched` … then
  `launched = true`); it then hears every return. For a privacy cover shown while
  hidden, branch directly on `page.visibilityState == "hidden"` or drive it from
  `change(...)` (LLP 1092 D14), never `after(1, ...)`: an elapsed-time timer runs
  after the background lifecycle callback returns and can miss iOS's app-switcher
  snapshot. To keep a return task out of launch as well, latch the hide (`task hid
  when page.visibilityState == "hidden" key=true` with `change(markHidden)` setting
  `wasHidden`) and gate the return on `wasHidden and page.visibilityState == "visible"`,
  clearing `wasHidden` in its action: under `prefer visibility-state hidden` then
  `visible` with no `clock settle` between, a pending `change` still coalesces away.
  (Web and iOS simulator, 2026-10-06; updated 2026-12-04.)
- **A hidden or frozen page fact under a drive is not a suspended process.**
  `prefer visibility-state hidden` changes visibility and the background fact;
  `prefer frozen true` applies the runner transitions defined for `frozen`, such
  as stopping a transport sequence. A later `clock +N` still runs every due
  timer and hatch callback, and replies and native announcements can land. Gate
  authored work on the fact it follows. Test OS suspension and its coalescing or
  wake behavior on a real host, outside the drive.
- **A jump gated on the tab that shows runs again on every return to it.** A
  tab's panel and its list stay mounted while another tab shows, so the list
  keeps the reader's place, as a `UITabBarController`'s tabs and SwiftUI's
  `TabView` keep theirs. A task gated on the tab (`task reveal when
  top(nav).name == "board" key=station` with `after(1, jumpNow)`) re-arms when
  the gate turns true again: switching to another tab and back runs its
  `scrollIntoView` and throws that place away. Fix: gate the jump on what should
  move the list (the data loaded, the station or filter chosen: its `key`), not
  on which tab shows; run a jump the reader asks for (a Now button) from its
  press. (Bake-off r25, timetable: Saved and back took the board from 07:34 to
  05:00.)

- **A mixed native bake alone does not include its Rust source in the JS web build.**
  A source composed with `exact_js_bake::build_mixed_with` still needs a module
  crate exporting that source through `exact_logic_abi::export!`, named by
  `rust.module.package` in app.json. Without it, the JS target calls TypeScript
  for the Rust source and gets `UnknownSource`. The canvas gallery's `logic/`
  crate and manifest show the declaration. (Web capture smoke, 2026-11-12.)

- **A data answer past 16 MiB fails only on the JS target.** A 64 MiB string from
  a Rust source loaded on the wasm web host and on Linux, and on the JS target
  the resource failed (`Rust module rejected the call`). Cause: the JS target's
  Rust data seam carries at most `MAX_HOST_WORK_BYTES` (16 MiB) a message; the
  runner's own data source has no such cap. Keep an answer under 16 MiB, or page
  it. (LLP 1090 conformance plan, `host/web-js/conformance/budget.contract`.)

- **A finger on a card's ellipsis title does not lift the card on the web.** A `text`
  inside a `reorderFor` grip with `overflow-x="hidden"` (which `text-overflow="ellipsis"`
  needs) is a scroll container, and `touch-action` is resolved from the touched element
  up to its nearest scroll container (Pointer Events), so the grip's `none` is never
  consulted: where the page can scroll the browser takes a touch that starts on the
  title, and nothing lifts; the journal says `reorder: the browser took the touch contact on a grip to scroll before it lifted` and names the scroll container (LLP 1102 §3.17). A mouse, or a finger on the grip's
  padding, works. Driven at phone size on the web: the card stays; without the overflow,
  or with `touch-action="none"` (or `pointer-events="none"`) on the title, it moves. Fix:
  put `touch-action="none"` on that text too. (Authoring bench, LLP 1087, r32 and r33
  t4-kanban, 2026-10-06.)

- **A button row's ellipsis title runs off the screen instead of truncating.** Cause: a
  `button` is as wide as its content, as HTML's `<button>` is, `display="flex"` or not,
  and a `white-space="nowrap"` title's narrowest width is the whole title, so the row
  takes it: in Chrome a 1,052 px row on a 440 px page. `min-width=0` on a column inside
  does not help; it narrows the column only once the row is narrower. Fix: give the
  button `width="100%" box-sizing="border-box"`, and put the row's side inset in the
  list's `padding` or the button's own, not a margin, which 100% does not include
  (Linear Port, 2026-10-19; `issues/closed/20261020-list-row-max-content-width.md`).

- **A second card drag right after a drop does nothing.** A drag that starts before
  the last one's session ends is refused (LLP 1094 D8): the drop is held until its move
  shows (a second at most; [the agent guide](contract-for-agents.md#views-layout-and-interaction),
  boards). A new drag ends the landing that follows at once (LLP 1102 §3.18), so only
  the hold refuses; the journal says `reorder: a drag refused: the last drop is held
  until its move shows`, and the agent's `drag to` reply carries it as `note` (LLP 1102
  §3.17). A board whose drop
  sends a mutation that `refreshes` its cards holds until storage answers, so a quick
  second drag is easy to lose (a person's, or a test's: two `drag to` steps in a row).
  Fix: in a test or drive put `clock settle` between drags. Showing the move in
  the drop's own commit (an `overlay` on the cards' source, or the board in state the
  action writes, saved through the mutation) only removes the wait for storage, which
  shortens what a person meets. (Authoring bench, LLP
  1087, r26 and r29 t4-kanban, 2026-10-05.)
- **A white band over a grey list: a seam across the screen.** Cause: an inset-grouped
  `list` under content on the plain page (a readout and its buttons over a stopwatch's
  laps). Its ground is the grouped grey, and the page above it stays white; a hand-built
  `UITableView(style: .insetGrouped)` under a white view shows the same seam, and
  round 30's grader named it. Fix: rows under a screen's own content are a
  `listStyle="plain"` list on the page's white, as the Clock's laps are; keep
  inset-grouped for a list that is the whole screen.
- **A native sidebar separator needs another touch to redraw.** Cause: a native
  module's own sidebar table reloads its rows during a row's selection and selects
  the same row again. Keep the cells and update selection only when it changes;
  reload when the row data changes. A list beside its detail needs no table of its own:
  its route asks (`navigationSplit="split"`, LLP 1127), and UIKit's split keeps the
  detail's row selected, which UI Gallery's tests compare before and after an extra touch
  (`apps/ui-gallery/tests/GalleryUITests.swift`).
- **A sideways swipe on a row opens it.** Cause: the row has no swipe actions. A
  `UITableView` or SwiftUI `List` row with none is selected by a horizontal drag of any
  length or speed, and one with trailing actions only is selected by a rightward drag;
  Exact does the same. Graders flag it when the other app's rows swipe (bake-off r28,
  r29, and r31's podcasts and recipes). Fix: give rows the swipe actions their screen
  implies, `delete=` or a swipe row (`contract vocab swipe`). (Measured on iOS 27 with
  the bake-off driver, 2026-10-28.)
- **A live list hitches once a tick when its data module rebuilds every row.** Cause: an
  `every(1000, step)` that refreshes a resource answering all 260 tickers, each with
  `toLocaleString` prices (Hermes makes a new `Intl.NumberFormat` per call) and a
  60-point chart string. The clock's advance waits for that answer on the main thread:
  45–60 ms each second, several dropped frames mid-fling. Fix: format with one
  `Intl.NumberFormat` made at module load, keep what only a detail screen shows (its
  chart) out of the per-tick answer, and limit each tick's work to the rows that
  moved. (Round r21 watchlist, measured with the scroll-feel probe, 2026-10-26.)
- **Scrolled up, a chat's messages showed through the composer under it.** Cause: a
  virtualized `list` draws its rows past its bottom edge, under the views that follow
  it, and a composer row with no background shows them; `check` reports each such text
  as overlapping the composer. `overflow="hidden"` on the list is refused
  (`lower-collection-flow`). Fix: give the bar after the list a background
  (`background-color="-exact-background"`, which leaves the screen at rest as it was) or
  a material (`backgroundMaterial="ultra-thin"`, as `apps/messages`'s composer bar has).

## Native presentation and navigation (iOS)

- **A name across a push flies with nothing else written (LLP 1013.004).** On iOS a
  `sharedElement` name the leaving and the arriving route each hold once flies alongside
  UIKit's push, pop, back swipe and full-screen presentation; no `-exact-layout-transition` is
  needed. A name held twice in a route, or in a sheet, stays
  put. The zoom's own element is `navigationSource=`'s `id` (`ZoomPushIOS.swift`, iOS 18 and
  later); beside a zoom no name flies, and the destination's ride the zoomed card. Film on the agent's clock skips
  UIKit's transitions, which run on their own: film them under `--timing platform`, whose
  frames are sampled on the wall clock and not reproducible, or record the simulator
  (`xcrun simctl io booted recordVideo`) and read its frames.

- **A cold launch flashes the wrong colour, and no screenshot shows it.** The launch
  screen is `host.ios.launchImage` centred on the launch colour, which a top-level
  `background_color` names in every scheme, so a lone `"#ffffff"` launches white in dark
  mode too; `color_scheme_light` or `color_scheme_dark` names one scheme's alone. Unnamed,
  it is on iOS the app's own background where the build can read it, every route agrees (a
  colour or a theme's colour on each route, else the root) and nothing may paint over it to
  the screen's edges, else the platform's (the grouped grey where every route scrolls a
  grouped list or writes `-exact-grouped-background`), and on Android and the web their own
  page, as a native app's: name none unless the launch must differ, as it may on Android and
  the web for an app with a background of its own, or on iOS where a launch recording shows
  another colour.
  Android's launch window takes the same colours, with the launcher icon on them from
  Android 12 unless `host.android.launchImage` names a picture or `false`. It is gone before a screenshot
  can be taken: record one (`xcrun simctl io <udid> recordVideo launch.mp4`, then `simctl
  launch`; `adb shell screenrecord` on Android) and read its frames (the euxy port's white
  launch, 2026-10-21).

- **A changed launch colour shows the system's background on a simulator that launched an
  earlier build.** The simulator's launch-screen service (`splashboardd`) keeps the asset
  catalog it first read for an app id, through reinstalls and uninstalls, until the service
  or the simulator restarts. A launch colour's name ends in a digest of its value, so a
  changed colour is missing from the kept catalog and the launch is white, or black in dark
  mode; a changed picture still draws, from the PNGs beside the catalog, in its light
  version. Fix: restart the simulator (`xcrun simctl shutdown <udid>`, then `boot`) before
  judging a launch screen. A physical iPhone was not checked.

- **A sticky child under the bar covers the first row at rest.** Cause: a `top` written
  as the bar's height to clear it (React Conf's day picker, `top=114`). A route's
  scroller begins at the bar's bottom, as a web scroller begins below a header in flow,
  and `top` counts from there: at `scrollTop` 0 the box is moved down by `top` over
  what follows, as Chrome draws it, and once scrolled it pins that far below the bar.
  Fix: `position="sticky" top=0` pins it at the bar's bottom, in flow at rest. `check`
  names the covered row ("under … at rest").
- **Edge-swipe back does nothing.** Cause: the pop gesture presses the control named
  by the root's `navigationBack`, and a route that declares one that is disabled
  refuses it (the log says "back gesture refused" and why). A route with no such
  control always goes back (LLP 1115 D5). Fix: enable the control, or leave it out.
- **Browser Back restores a screen, but its Back returns to the screen just left.**
  Cause: an in-app transition used `open`, which replaced the current visit with
  the destination's declared chain. Browser Back then pushed the discarded URL
  above that destination. Fix: use `push` to keep the caller. `open` also keeps
  every current visit when the selected stack is a prefix of the declared chain;
  use it then to include an intermediate parent, or for a deliberate return such
  as Home (LLP 1038 §3, D7).
- **A `link` to a route does nothing on iOS or the Mac.** On the web the browser's
  Back and Forward and a `link` to a declared route work with no `navigate` handler:
  the runner pops or goes there itself (LLP 1115 D5, LLP 1115.000 D4.3). A native host
  has that only for Back; a link, or a URL the system opens, is refused there (the log
  says "navigate refused"). Fix: `navigate=follow` on the root and
  `action follow(url: string)` with `nav = go(nav, url)`, as every pattern has;
  `one-screen` keeps it with one route (LLP 1116.002, 1116.003).
- **A pushed screen's content is cut off and never scrolls, or its large title never
  collapses.** Cause: a route is a box, not a scroller; a title collapses only with
  the scroller right after the route's `header`. Fix: a `scroll flex=1 min-height=0`
  right after the `header`. It is the bar's scroller with nothing written, and
  `navigationScroll="id"` on the route names a different one
  (docs/contract-for-agents.md, "Routes and web documents"). The compiler refuses
  a name nothing in the route carries, or one on a box that never scrolls (`lower-route-scroll`). **Candidate diagnostic:** the
  compiler could refuse a named scroller that is not right after the `header` (an
  iOS-only rule today, so not refused). Apple's `logs` journals `route-overflow`
  after first pixel at the settled window offer when no scroller reaches the
  route's in-flow overflow: an ancestor's or the document's stops at a clip or a
  native block, and never moves content that stays in the route's box out of its
  padding. A fitting layout clears suppression.
- **A `navigationKey` route scrolls on the web but expands to content height and stops
  scrolling on Android, iOS, macOS, Linux, or Windows.** Cause: the route relies on
  in-flow flex sizing (such as `position="relative" flex=1 min-height=0`) without
  `position="absolute"` or a definite `height`. Native hosts lay each active route out
  in its own block containing block, where `flex` and `flex-grow` with `height: auto`
  have no effect, while the web still lays it out inside the parent flex container.
  Fix: write `position="absolute" inset=0` or a definite `height` (such as
  `height="100%"`) on the route. **Diagnosed:** the compiler warns (`lower-route-flex`).
- **The root screen has no native bar, and the log says `navigationKey "0" matches no
  route`.** Cause: the list route is keyed by a name (`navigationKey="items"`, as the
  `list-detail` and `rest` patterns key it) while the root names the visit,
  `` navigationKey=`${top(nav).id}` `` (`"0"` at the stack's root), so at the root no
  route is selected and nothing is projected. A closed sheet or a popped screen leaves
  the route beneath it live (LLP 1035.001 D1, amended); it used to stay inert on the web
  and blank on iOS (chat-rooms, bake-off round 6). Fix: key them alike: every route
  `` navigationKey=`${e.id}` `` under a `` `${top(nav).id}` `` root, or the patterns'
  root expression, `"items"` while the list is on top, with the named list route.
  **Diagnosed:** the compiler warns (`lower-navigation-key`), and for the reverse, a
  root keyed by a literal over routes keyed by id, where no push is ever shown (a tap
  on a row did nothing, chat-rooms round 12, about eight minutes).
- **A sheet won't swipe down to dismiss.** It springs back (the log says "modal
  dismissal refused: …" and why). Cause: the sheet declares the root's `navigationBack`
  control and it is disabled, or the sheet has `closedby="none"`; a sheet with no such
  control always swipes down (LLP 1115 D5). Each refused attempt runs the route's
  `cancel=action`, which can open a save-or-discard `alertdialog` over the sheet.
  (`ModalIOS.swift`, `refusesDismissal`.)
- **A sheet's swipe down throws away the edit.** Cause: its Cancel is the root's
  `navigationBack` control (`id="back"`, as the examples name it), which a swipe down and
  the agent's `back` press, and this Cancel reverts. Fix: when a swipe down keeps the
  edits (the original's does), give Cancel another `id`; the swipe down then dismisses
  without pressing it, and on the Mac Cancel leaves the sheet's Cancel slot for its header
  (euxy port).
- **The app looks like an imitation of iOS.** Cause: controls built from boxes
  (a painted switch, buttons laid out as a tab bar or a title bar, rows drawn as a
  grouped list), and values copied from a screenshot: Apple's system colours as hex
  (`#8e8e93`, `#007aff`, `#f2f2f7`), headings as `font-size=34 font-weight=700`, a
  large title or a search bar painted in the content. Each is a tell: it misses dark
  mode, Increased Contrast and the next iOS. Fix: the native Contract forms
  ([the agent guide](contract-for-agents.md#views-layout-and-interaction), "Prefer
  native controls"): a `header` with a `role="heading" aria-level=1` (the large
  title) and an `input type="search"` (the bar's search field); a colour role
  (`-exact-secondary-label`, `AccentColor`, `-exact-grouped-background`) or nothing
  where you would write a hex. A hand-built lookalike of a system control is a bug.
  Match a reference's structure and controls, not its pixels; copy
  [`apps/shelf`](../apps/shelf/app.contract), the recipe, and run `bun
  scripts/no-tells.mjs <app>`, which lists every literal colour, font size and weight
  left. (Exact-new iOS app feedback, 2026-10-04; LLP 1115.)
- **Dark mode is unreadable: white text on a light card, labels lost on a light page.**
  Cause: a brand written as hex on a page, a card or text (`#f3f5f1`, `#ffffff`,
  `#18392d`); it stays the same in dark mode while the platform's text and controls
  turn dark. Four of round 4's five hex-heavy bake-off apps broke so. Fix: write no
  colour (the accent is the platform's blue; a brand is an `app.forma`); surfaces and text
  are roles (`-exact-label`) or unsaid. Look in both schemes: `"prefer prefers-color-scheme dark"` as a drive's
  first op, or `prefer prefers-color-scheme dark` before a test's first
  observation. A later `prefer prefers-color-scheme light` switches back.
  (LLP 1116.002 D1.)
- **A card disappears on a white page.** In light mode on iOS and the web,
  `-exact-secondary-grouped-background` is white. Use `-exact-secondary-background`
  on a plain page and `-exact-secondary-grouped-background` on a
  `-exact-grouped-background` page. For a surface inside the card, use the
  matching `-exact-tertiary-background` or `-exact-tertiary-grouped-background`.
  On the Mac, both card roles use AppKit's under-page grey. For a lighter inset
  surface, set the card's `background-color` to a custom token with light and
  dark variants. (LLP 1116.003 D3.3.)
- **The agent's screenshots and tree don't show the native bars.** Under
  `scripts/agent.mjs` the navigation bar, tab bar, `UIMenu`s and header search are
  not presented; the authored header, tablist and popover paint instead, by default.
  To see the bars, the tab bar and sheets as a person does, drive with `--chrome
  platform` and take `screenshot out.png window`. Menus stay the agent's popovers.
  On the Mac a painted `role="menu"` popover uses AppKit's menu panel where its
  author wrote no surface in any state. It has no minimum width and defaults to
  5 points of padding on each side. Native buttons without a `buttonStyle` are
  borderless, at least 24 points tall, with the title inset 11 points at either
  end unless authored sizing or padding says otherwise. An `hr` reserves
  11 points including its margins by default and has the same inline inset.
  A person gets an `NSMenu` for a menu of that shape, which draws none of the
  rows' own colours. On the Mac the same switch shows a `dialog` and a modal
  route as sheets and a popover that is no menu as AppKit's popover. Each is
  a window of its own, so a plain
  `screenshot` (the viewport's own drawing) leaves it out and says so
  (`notShown`). An iOS launch no driver reaches (`simctl launch` with
  `EXACT_AGENT=1` and `EXACT_AGENT_FAIL_FETCH`, no socket) shows the native bars
  and menus, its fetches still failing. (Signal Clone, builds 5 and 10; Splitter,
  rough 4 and 11; Recipe Finder, round 27.)
- **A header with more buttons than the bar has room for loses the rest to UIKit's
  overflow menu.** UIKit shows the first buttons as bar items and lists the others
  under a More (…) button: a 402-point bar showed a symbol and two worded buttons
  of 33. Under `--chrome platform` a `tap` on one of the others is refused (`its bar
  item is in the navigation bar's overflow menu`): the driver does not open that
  menu. Fix: write only the buttons that fit, and put the rest in one menu button
  (a `button` with a `popovertarget`). (#738; iPhone 17 Pro and iPad Pro 11-inch
  simulators, iOS 27.0, 2026-11-16.)
- **An `EmptyState`'s button sits at the bottom of the screen.** Cause: the part
  takes the free height it is given, so a `button` written after it lands at that
  space's foot. Fix: indent the button under the `EmptyState` call, its slot.
  (Recipe Finder, round 27.)
- **An overlay's backdrop stops at the navigation or tab bar.** Cause: content
  inside a route draws under the native bars. Fix: render full-screen overlays
  (menus, action sheets) as root children after the tab container, or as a
  `navigationPresentation="fullscreen"` route. (Signal Clone, build 10.)
- **A full-screen route on iOS shows bands above and below its content.**
  Cause: the host keeps the route's content clear of the status bar and the home
  indicator (LLP 1123 D3), so a child at `position="absolute" inset=0` starts
  below the status bar and ends above the home indicator. Where the route paints
  nothing, the bands show the nearest ancestor that paints a background, else
  the platform background (the theme's page ground when set).
  `system-bars-hidden=true` leaves them on a phone with a notch
  or Dynamic Island, whose insets stay when the bars hide. Fix, where the
  content needs only a backdrop: give the route's own column the background
  (`background-color`, with `color-scheme="dark"` for a photo viewer): it fills
  the screen to its edges, and where it is translucent, or fades out, the page
  the route covers shows through. Fix, where the content itself must reach the
  screen's edges (a full-screen canvas, a camera, a map): put
  `-exact-safe-area-ignore="container"` on the route and place its controls
  with `var(--exact-safe-area-inset-*)`, which still reads the route's insets.
  (Excord's image viewer, 2026-10-27; #759, iPhone 12 and iPhone 17 Pro
  simulators, iOS 27.0, 2026-11-16.)
- **A Mac glass panel shows sharp content behind a wrapper.** AppKit's
  `backdrop-filter` samples only the parent's subtree, even when every wrapper
  is transparent. Make the glass a direct sibling of what it covers; put a
  floating composer beside its scrolling transcript. CSS `backdrop-filter`
  does not select the native-glass viewport path, so check its compositor blur
  with `agent macos "screenshot glass.png window"`. Only native Liquid Glass
  (`backgroundMaterial="glass"`, an `NSGlassEffectView`) selects the
  WindowServer viewport path. `backgroundMaterial="sidebar"` and the other
  `NSVisualEffectView` materials do not. If the WindowServer has no picture,
  the viewport restores canvas readbacks, falls back to the ordinary
  layer-tree capture and notes that glass was not composited. A capture
  flushes, waits two display refreshes and reads the window without inserting
  any view into it. The server's empty picture cannot distinguish a locked
  screen from a sleeping display.
  (T3 Code backdrop case B; LLP 1053.000 §3.)
- **On the Mac a `text` with a material shows no words.** AppKit's effect view is drawn
  over the words of the `text` that asks for it: `text "Saved" backgroundMaterial="thin"`
  is an empty pill there, while iOS and the web show the word. Give the `text` a
  `background-color` instead, or put the material on a box around it.
  (`vocab toast`'s pill; macOS 27.0, 2026-12-03.)
- **A link in the app's own scheme never matches.** `signalclone://connect?x=1`
  reaches the root's `navigate` handler as the location `/connect?x=1`: the scheme
  is dropped and the host becomes the first path segment (`location_of`, LLP 1038
  §3). `signalclone:///connect?x=1` and `signalclone:/connect?x=1`, with no host,
  are `/connect?x=1` too. Fix: match on the path (`location.startsWith("/connect?")`),
  not the URL.
  (Signal Clone, phone path.)
- **VoiceOver reads the screen behind a full-screen overlay.** A call screen
  or menu drawn as a root child above the bars hides the chat list from sight,
  not from VoiceOver: it still reached the rows and the native tab bar behind.
  Fix: a route with `navigationPresentation="fullscreen"`, which UIKit presents
  over the bars with the page under it inert; or `aria-modal=true` on the overlay's
  root (LLP 1080.003), so on iOS its siblings, the tab container and its bars among
  them, are skipped while it shows. (Signal Clone, build 13.) Not `role="dialog"`
  on the box, which gets no dialog behaviour (`lower-dialog-role`), nor
  `role="alertdialog"` on content you lay out: see the next entry.
- **`role="alertdialog"` refuses a dialog laid out in a `column`.**
  `lower-alertdialog: … a `column` row is not text, an action or the cancel`.
  Cause: an `alertdialog` popover or `dialog` is a native confirmation (LLP
  1021, LLP 1115 D6: iOS's alert or sheet, macOS's menu), whose rows can only be text, buttons that
  close it, one cancel, and, in the alert's shape, text fields (a rename prompt's `input`).
  Fix: a modal you lay out yourself is a sheet, a route
  with `navigationPresentation="modal"` (recipes/navigation-stack.md); keep
  `alertdialog` for a flat list of text, fields and buttons. (x2apps onboarding's Delete
  account?, 2026-10-04.)
- **`tabIndex` on a module tag is refused.** `` `paint-surface` has no attribute
  `tabIndex`; `tabIndex` is spelled `tabindex` here ``. Cause: HTML's
  `tabindex` is now an attribute on every element and module tag's box (LLP
  1088 D7.3), with no DOM-property alias. Fix: write `tabindex` (x2apps paint,
  2026-10-04).
- **Under `viewport-fit="cover"`, `env()` padding inside a route clears the insets twice.** A
  route is laid out in its content root, its area less its whole safe area, the status bar and the
  home indicator included (LLP 1123 D3), so `env(safe-area-inset-top)` on a header or a box inside
  the route adds the status bar a second time. Fix: drop the inner padding. To pad an edge yourself,
  take it first: `-exact-safe-area-ignore="container left right"` on the route, and
  `padding-left="var(--exact-safe-area-inset-left)"` on the boxes that hold content. On the web a
  route's bar pads by the top inset itself, so a route with a bar that also pads its own top clears
  the status bar twice there: leave that route's top to its bar. (Signal Clone, build 5; LLP 1123 D3,
  2026-11-12.)
- **A full-bleed picture stops at an iPhone Duo's side bar.** A hero under
  `navigationBar="transparent"` filled the width on an upright phone; on an unfolded
  Duo it stopped 84 points short of the right edge, with a strip of the page's colour
  beside the status bar. Cause: a route clears its sides as it clears its bars (LLP
  1123 D3), and a picture is content. Fix: `-exact-safe-area-ignore="container left right"`
  on the route, and `var(--exact-safe-area-inset-left)` and `-right` as padding on the
  boxes that hold text and controls, so the picture and the backgrounds reach the edge and
  the words stay inside. The opposite mistake has the same repair: a route that says
  `-exact-safe-area-ignore="container"` for a colour that fills the screen, and pads only
  the top and bottom, draws its words under the side bar. Both show only where a side
  inset is not zero: check on an unfolded iPhone Duo or a phone held sideways. (On View,
  2026-11-29.)
- **A banner at the root of a tabbed app stays under the status bar on iOS.** A
  root-level `position="absolute" top=0` box padded with `env(safe-area-inset-top)`
  is drawn at y 0, and one at `top="calc(env(safe-area-inset-top) + 8px)"` at y 8.
  A box over the routes that fills the root (`position="absolute" inset=0`) covers
  the screen the same way: a row at its top is under the status bar, where a touch
  does not reach the app.
  Cause: under the default `viewport-fit="auto"`, a root that holds a native
  container (a root `tablist`, a navigation stack) covers the whole screen so its
  bars reach under the status bar, but `env()` stays 0; the host clears each route's
  content of the status bar and its bars in its content root instead (LLP 1123 D1, D3).
  Padding by `env()` inside a route adds 0 to that clearance. To place the banner,
  use `top="calc(var(--status-top) + 8px)"` with
  `--status-top="var(--exact-safe-area-inset-top)"` on the full-height root outside all
  owners (LLP 1123 D9). The route itself reads 0 on every edge it keeps cleared.
  Add `-exact-safe-area-ignore` to take an edge, or read the raw owner's inset on
  Apple with `var(--exact-owner-safe-area-inset-top, 0px)`. A `top` that reads
  the banner's own inset warns `lower-value-moves-reader`. A box that covers the
  screen pads its top with the inset and its bottom with `var(--exact-safe-area-inset-bottom)`: its
  background still reaches the screen's edges, and its rows start below the status
  bar and end above the home indicator. A screen shown over the whole app is a route
  with `navigationPresentation="fullscreen"`. (euxy port's "COPY SAVED" notice,
  2026-10-21; bake-off r34 gradebook-ios, 2026-10-30.)

- **After a relaunch on iOS, a form opens with old values and ignores the fresh answer.**
  While the data module is not ready, a native host (and the wasm web target) can make
  the form's child from the resource's kept answer: a device-state reader's last small
  answer for the same arguments. A child's states start once, so the fresh answer does
  not reset them, and a write the resource did not hear about leaves that kept answer
  old. The default web JS target keeps none, so a web run never shows it. Fixes: [the
  agent guide](contract-for-agents.md#composition-and-lifetime), the form that edits a
  saved record (refresh the resource after each write, or key the child by a string or
  number from the answer). (Authoring bench, LLP 1087, ios19, ios22 and ios32
  t7-wizard, 2026-10-05/06.)
- **A screen keyed on the signed-in user shows its kept answer on some relaunches only.**
  A kept answer whose identifying argument is still `""` or `none`, or reads a
  device-state resource on its placeholder, waits (`logs`: `feeds's kept answer is
  waiting for its identifying arguments`) and shows when the argument reaches the
  value it was kept for. Once the data module is ready, the resource is asked for the
  empty id meanwhile; if that answer lands before the id, it is kept in the entry's
  place and the id's arrival has nothing to show. An id from a resource that reads
  no device state, on a placeholder that is not empty (`"nobody"`), is a known
  mismatch, which `logs` names with the resource it read but never with either
  identifying value. A resource whose `when` stays false until the id is set asks
  nothing for the empty id, so its kept answer still waits. (A React Native port's
  diaries, 2026-11-13; `runner/src/runner/kept_identity_tests.rs`.)
- **A grouped-list row you lay out loses its side insets, or its content runs off the
  card.** Cause: the sheet gives a custom row (a `row` that is not a title/value row)
  its padding, and `padding="12px 0"` replaces all four sides, so the row's content
  starts and ends at the card's edge; a `row`'s children are a flex row, so a `column`
  or a bar inside takes no width either. Fix: put the content in a `column flex=1`
  (`apps/shelf`'s Progress and Yearly Goal rows), which the sheet keeps 15 from the
  card and the separator, or make the row itself a `column`, which stacks its children
  (LLP 1116 D2); to choose that space write the row's `padding-top`/`padding-bottom`
  only, which replaces the column's. A plain column of one or two texts becomes
  a standard subtitle cell on iOS. An authored height, background colour or
  corner radius on the row or column keeps its views; a subtitle column's
  `min-height` does too, as does `align-items` or `justify-content` on either
  a nested column or a row laid out as a column. Such nested columns get no
  subtitle block padding for a literal box value or a ternary arm that writes
  one; a `none` arm keeps the platform padding. Other expressions keep that
  padding because they may evaluate to `none`; write explicit padding to control it.
  The platform's interline gap stays. A column with `height=300` and no authored
  padding or border has a 300 pt border box. Classes count too. (Shelf recipe; grouped tile, #327.)
- **A grouped row with an accessory ignores its own horizontal alignment on iOS.**
  Put the content to align in an inner `row width="100%"` with its own
  `justify-content`. A plain row of text and images with a literal alignment
  gets that inner row automatically. (#3245.)
- **On iOS, a custom grouped row's leading symbol and line differ from a standard row's
  right to left or at an accessibility size.** Cause: a row the platform's cell can't
  express (a badge before its chevron) is its own views carried into the cell; iOS draws
  its leading symbol as a standard cell's image and starts its line under its content,
  but right to left its views are not mirrored, so the line stays UIKit's own, and at an
  accessibility size the sheet's symbol slot (24 by 20) doesn't grow, so the symbol keeps
  its slot's size. Both are QUEUE'd; nothing to write differently. (Harmony, 2026-10-21.)
- **A text field or `textarea` in a grouped-list row written `appearance="none"` reads
  as plain text on the web.** Cause: `appearance="none"` is the author's bare box on
  every host: on a desktop page an 18 px line with no border or background, a small
  target ("inputs read as plain text", bake-off round 7). Fix: leave the field unsaid.
  Each host draws its field in a row: iOS borderless in its cell, which is the field (a
  tap anywhere in the row reaches it), the web and macOS a field with its line, corners
  and height (LLP 1116.005 D2), as `apps/shelf`'s add sheet shows. (Shelf recipe,
  2026-10-10; round 7, 2026-10-11.)
- **A `popover="auto" role="menu"` styled with a literal `background-color` for the web
  keeps that fill on Android.** Cause: Android's projected dropdown menu honors an
  explicitly written `background-color` and uniform circular `border-radius` on the menu
  popover container (LLP 1115.001 D10), deriving legible ink from the fill's luminance;
  if you write a hardcoded light color such as `#ffffff` solely for the browser, Android
  will paint a light menu in dark mode too. Fix: omit `background-color` to inherit the
  platform's Material surface, or use `light-dark(...)` / system color roles so light and
  dark modes both look right. Non-uniform or elliptical `border-radius` falls back to
  Material's 4 dp and logs once. (LLP 1115.001 D10, #1956.)
- **A `dialog` with a literal `id` in a shared component or under a `for` fails the build (`lower-duplicate-id`).**
  Cause: tab stacks stay mounted, and a `dialog`'s `id` names one mounted dialog, as HTML `id`s are unique (LLP 1021).
  After component expansion, two `dialog` elements with the same literal `id` not on exclusive arms of one `if` or `match`, or a single literal-`id` `dialog` under a `for` (including a tab's stack `for e in t.stack`), can be mounted twice at once and are refused.
  Fix: give each dialog its own `id` — pass `id: string` as a prop to a shared component, or under a `for` build it from the row's key such as ``id=`edit-${e.id}` `` and pass that string to `showModal`, `close` and `commandfor` — or move an app-wide `dialog` out of the repetition. Computed `id`s are never refused; where two mounted elements end up with one, every host takes the first in tree order, as `document.getElementById` does, and an action's command journals the `id`. (LLP 1021, #3364.)

## Porting a React Native app

What a port writes from habit, what the compiler says, and what to write (the euxy port,
2026-10-17: 19 of 50 compiles refused, most of them these). A warning builds; fix it anyway.

| React Native writes | Exact says | Write |
|---|---|---|
| `line-height=20` | `lower-line-height-multiplier` (warning) | `line-height="20px"`: a bare number is a multiplier, as in CSS |
| `color="rgba(0,0,0,0.5)"`, `"#00000080"` | `lower-colour-one-scheme` (warning) | a role (`-exact-secondary-label`, `-exact-fill`), `light-dark(<light>, <dark>)`, or nothing |
| `` text `${n} cards` `` | `lower-count-plural` (warning) | `` `${n} ${n == 1 ? "card" : "cards"}` `` |
| `0% rotate=-2deg` in `keyframes` | `syntax-unquoted-length` | `0% rotate="-2deg"`, each keyframe on one line |
| `width=50%`, `height=100%` | `syntax-unquoted-length`, at the number and the `%` | `width="50%"`: a value with a unit is a string. `width=a % b` stays a remainder |
| `tags.find(t => …)` | `syntax-method-call` | `first(tags.filter(t => …))`; in each row of a list, `lower-row-lookup` (warning): join it in the data module |
| a helper action reading state its caller just set | `analyze-read-after-assign` (warning) | `let next = …` in the caller, `n = next`, pass `next` |
| `width=120` on a box of text | `lower-text-px-width` (warning) | let the content size it, or, where the width should grow with the text, `` width=`${120 / 17}rem` ``: 120 pt at iOS's default text size, where `7.5rem` is 127.5 pt |
| `numberOfLines`, `ellipsizeMode`, `resizeMode`, `textTransform`, `fontVariant` | `lower-unknown-attr` | `line-clamp`, `text-overflow`, `object-fit`, `text-transform`, `font-variant-numeric` |
| `backgroundColor`, `flexDirection`, `onPress`, `activeOpacity` | `lower-unknown-attr` | `background-color`, `flex-direction`, `press`, `-exact-press-opacity` |
| `paddingHorizontal=16` | `lower-unknown-attr` | `padding-left=16 padding-right=16`, or `padding="0px 16px"` |
| `marginVertical=8` | `lower-unknown-attr` | `margin-top=8 margin-bottom=8`, or `margin="8px 0px"` |
| `useWindowDimensions().width` used as a pane's width | nothing: the window and pane can differ | `exactViewport().width` is the window's; use `resize=<action>` on the pane for its content-box width. A sidebar, sheet or split view can make it narrower ([viewport units](contract-for-agents.md#viewport-and-container-units)) |
| `shadowColor`, `shadowOpacity`, `shadowRadius`, `shadowOffset`, `elevation` | `lower-unknown-attr`, `lower-attr-tag` | one `box-shadow="<x>px <y>px <2 × radius>px <colour>"` (below); nothing when the same style has `overflow: "hidden"`, which iOS draws without its shadow |
| `` line-height=`${28 / 17}` ``, `` width=`${n}` `` for numeric `n` | `lower-attr-value` | `line-height=(28 / 17)` for a multiplier, `width=n` for pixels or `` width=`${n}px` `` |
| `font-weight="bold"`, `"600"` | `lower-attr-value` | `font-weight=700`, `font-weight=600` |
| `fontSize: 16` | nothing; `verify` lists it as a fixed size | `` font-size=`${16 / 17}rem` ``, or a text style (`font="-exact-body"`) where the platform's body is meant: React Native's `fontSize` follows Dynamic Type by default (`allowFontScaling`), and a bare number here is points that do not (LLP 1115.000 D12). `1rem` is the root font size: 17 pt at iOS's default text size, 13 pt on the Mac (`NSFont.systemFontSize`, which the Mac's text size does not change) and normally 16 px on the web; an authored root font size changes it on every host, and the user's text size on iOS and the web. `font-size=16` is a fixed 16 pt |
| `Text` with no `fontSize` of its own or inherited | nothing | `font-size=14` for a fixed size, or `` font-size=`${14 / 17}rem` `` to scale from it: React Native's default is 14 pt, and unstyled text here is the platform's body, 17 pt at iOS's default text size |
| `withTiming(x)`, `withSpring(x)` with no configuration | nothing: neither function has a counterpart | a `transition` on the property that changes ([motion](recipes/motion.md)). Read the defaults in the installed Reanimated: in 4.7.1 timing is 300 ms with `Easing.inOut(Easing.quad)`, and the spring has stiffness 900, damping 120, mass 4. `transition="translate 300ms ease-in-out"` keeps the duration with a different curve; `transition="translate -exact-spring(900, 120, 4)"` takes the spring's numbers. Whether either ends when Reanimated's does, or follows Reduce Motion as it does, is not established |
| `Gesture.Pan().activeOffsetX(…).failOffsetY(…).minPointers(2)` | nothing: no attribute sets a threshold or a pointer count | `pan` with `touch-action` is the drag the platform recognizes, without these thresholds, and its iOS recognizer takes one touch. Where the gesture needs two fingers or thresholds of its own, add a recognizer through an [access hatch](reference.md#access-hatches) |
| `ScreenOrientation.lockAsync(OrientationLock.LANDSCAPE_LEFT)` | nothing: both landscape words compile | on iPhone `orientationlock="landscape-secondary"` is UIKit's landscape left, and `LANDSCAPE_RIGHT` is `"landscape-primary"`. The lock holds while its element is displayed, with no unlock call: when the element goes, another displayed lock or the platform decides ([the reference](reference.md#lock-the-screen-orientation) has the manifest's limit and iPad's) |
| `transform="rotateX(45deg)"`, `transform="translate(50%, 0) skewX(5deg)"` | `lower-attr-tag` | `rotate="45deg x"`, `translate="50% 0" transform="skewX(5deg)"` (a box's `transform` takes 2D CSS functions with `px`/angle units; 3D functions and percentage translates stay on the individual rows) |
| Expo's `NativeTabs.Trigger role="search"`, SwiftUI's `Tab(role: .search)` | `lower-attr-value` on `role="search"` | `rel="search"` on the root tab, written last. In a bar of five tabs or fewer, UIKit draws it apart on iOS 26, and on iOS 27 only with `autofocus` on its root's header search field; with no field, the app's `tabs` hatch sets `prominentTabIdentifier` once (`contract vocab search`) |
| a `ScrollView` in a `flex: 1` `View`: `column flex=1` › `scroll flex=1` | `lower-scroll-grows` (warning) | `min-height=0` on the column; the scroller alone needs none |
| `borderWidth` and `borderColor` without a style (solid in RN) | `lower-border-unstyled` (warning) | `border="1px solid" border-color="…"`, or add `border-style="solid"` to the written width; for one edge use `border-top-style="solid"` so the other sides stay absent |
| `alignItems`, `justifyContent`, `gap` on a `View` (a flex column in RN) | `lower-flex-on-block` (warning) | `column` or `row`: a `view` is `display: block`, as a `<div>` is |
| `flexDirection="row"` on a `Pressable` with content | `lower-flex-on-block` (warning) | `button display="flex"`, and `text-align="left"` where its text is not centred: a `button` is a block with centred text, as `<button>` is |
| `<SFSymbol name="x" size={N}>`, expo-symbols `SymbolView` | nothing; hand-drawn as an `svg`, or as `font-size=N`, the glyph comes out smaller | `image "symbol:sf/x" width=N height=N object-fit="contain"`, its tint as `color` ("Values beside an SF Symbol", below) |

Dividing by 17 keeps an iOS measurement at the default text size and follows the root
font from there. It does not reproduce React Native's `allowFontScaling` curve, and a
fixed length that holds no text needs no conversion.

What the original's style objects say is not always what its iOS screen shows. Port
what the screenshot shows. (euxy port against its Expo original, judged screen by
screen, 2026-10-16.)

- **Skia and Reanimated drawings port to Contract, not Swift.** Step strips, LED glows, rings
  and animated capsules are boxes, SVG, `box-shadow`, keyframes and transitions, which run on
  every platform and the agent can drive and compare. A native view is per-platform code to
  write and debug, and one added at launch slows it: keep it for platform APIs (video, maps).

- **A costly answer one screen shows is asked for at launch and on every edit.** euxy's
  share card, `resource share = shareInfo(pattern)`, encoded a QR code in the data module
  when the app launched and again each time a step changed, though only the share screen
  reads it. Cause: a root `resource` is asked for at launch and again whenever an argument
  changes, as a React component's `useMemo` would recompute on render. Fix: give it state
  the screen sets when it opens, `state sharing: option<Pattern> = none` and
  `resource share = shareInfo(sharing) as shape ShareInfo`, with the source answering empty
  for `none` (`null` in app.ts); the screen shows its card only when not `pending(share)`,
  since the last pattern's answer stays until the new one lands.

- **Compare each screen with its reference, not by eye:** `"screenshot .exact/x.png compare
  ref/x.png"` names each differing region's node and source line, a box's size measured in
  both pictures, and a wrong colour ([iOS driving](recipes/ios-driving.md)).

- **A scrolled sheet or screen ends 34 points higher than the original.** euxy's Edit
  Lane sheet, scrolled to its end, left 58 points under Delete lane where the original
  left 24. Cause: a React Native `ScrollView` does not inset its content on iOS
  (`contentInsetAdjustmentBehavior` is `never`), so its `paddingBottom: 24` was the whole
  gap and the last row sat over the home indicator. A route's last scroller in Exact is
  inset by UIKit as a hand-built one is (`automatic`: the home indicator's 34 points, and
  the tab bar's height on a tab; a dialog sheet's outer scroller is `always`), and the
  ported padding adds to that. That inset is the platform's, as a hand-built table view in
  a sheet has it (LLP 1116 D2). Its size depends on how the screen is presented and which
  scroller is last, so measure it in your port rather than copy a number: two euxy ports
  of the same sheet needed `margin-bottom=-10` and nothing. `layout` (no target) gives
  the scroller's line, `#465 [lane-form] ScrollView 0,214 402×660 … port 0,214 402×626`:
  the inset is its frame's bottom less its `port`'s, 874 − 840 = 34 here (the
  scrollport ends where UIKit's inset begins; the content still shows through the inset
  down to the frame's bottom, as a hand-built scroll view's does). The original's gap is
  its padding, which `screenshot … compare ref/x.png` measures as the last row's offset. Write `padding-bottom` = that
  gap less the inset; where that is negative, write `padding-bottom=0` and the rest as a
  negative `margin-bottom` on the scroller itself, which lowers its end into the inset:
  padding cannot go below zero, and a negative margin on the last child does not move
  it. Do not add `env(safe-area-inset-bottom)`.

- **Rows with a `minHeight`, or boxes with a `height` and padding, come out taller.**
  `padding="13px 16px" min-height=24` made
  every settings row 50 points where the original's were about 46, and the sections drifted
  down; `height=40 padding-top=4 padding-bottom=4` made euxy's note pads 48. Cause: React
  Native's boxes are all `border-box`, so its `minHeight: 24` counted
  the padding and did nothing; a Contract box is `content-box`, as CSS's is. Fix: drop a
  `minHeight` or `height` that the padding already passes, or write
  `box-sizing="border-box"` on that box. A web app under Tailwind ports the same way:
  its preflight sets `box-sizing: border-box` on every element, so a `width`,
  `max-width` or `min-height` written beside padding or a border was a border-box size
  there (a 388 px box with 34 px of padding and border is 422 px wide here).
- **Rows with text in them drift up the list.** Each Patterns row (a 16/20 name over a
  13/16 subtitle) was 67 points where the original's was 67⅔, so the eighth row ended 5⅓
  points high. Cause: on iOS, React Native (0.88's `TextMeasurementRounding.h`,
  facebook/react-native#53450) adds 0.001 pt to a `Text`'s measured height and width before
  rounding them up to the device pixel, so a `Text` whose measured height is already on the
  pixel grid (a whole `lineHeight`, at 1x, 2x or 3x) is one device pixel taller: one per
  `Text` box, not per line, so a wrapped `Text` gains one in all, and one without
  `lineHeight` or off the grid usually gains nothing. A UILabel, a hand-built UIKit port and
  Exact all give the line box its `lineHeight`. Fix, when a native port must match the
  original to the pixel: add the pixels as `-exact-hairline` of `padding-bottom`. In euxy
  at 3x the original's glyphs sat where Exact draws them without the extra pixels, so they
  go below the stack: under the name and subtitle, `padding-bottom="-exact-hairline"` on
  the subtitle and on the column that holds both; under a settings row's one text, on it.
  That put all eight Patterns rows on the original's separators to the pixel and the glyphs
  within a hundredth of a pixel (a hairline on each text kept the pitch but set the
  subtitle a device pixel low). Compare glyph positions against the reference before
  placing them elsewhere. `-exact-hairline` is a device pixel natively; on the web below
  1.5 dppx (a 1.25 display) it is 1 CSS px (`host/web/index.html`), so this is advice for
  the native targets.
- **A pressed style from `pointerdown`/`pointerup` state lags the finger.** React
  Native's `style={({ pressed }) => [styles.row, pressed && styles.dim]}` (or
  `TouchableOpacity`'s `activeOpacity`) ported as a `pressed` state the two handlers
  set waits on the runner at each touch, and replaces the platform's own press with
  nothing until it answers. Fix: `pressed && styles.dim` ports to
  `-exact-press-opacity=0.5` (its opacity), a pressed `backgroundColor` to
  `background-color` in `:active`, and a pressed text colour to `color` in that
  block. The host shows them while held (LLP 1061 D7). Drop the state and both handlers.
- **A floating button's shadow is heavier than the original's.** Cause: on iOS React
  Native drops the shadow of a view with `overflow: "hidden"` (its layer masks to its
  bounds), so the shadow its style declares was never drawn; CSS draws a `box-shadow`
  outside `overflow: hidden`. Fix: port only a shadow the original draws. One it does
  draw converts as `box-shadow="<x> <y> <2 × shadowRadius>px <color at shadowOpacity>"`:
  a CSS blur radius is twice the Gaussian's deviation, and Core Animation's
  `shadowRadius` is about the deviation. Mind a scale transform over the view (euxy's
  capsule was laid out at twice its size and scaled by ½), which scales its shadow too.
- **A capsule with a rim is a few points larger than the original's, and grows when the
  rim thickens.** euxy's was 184 × 68 points where the original's was 180 × 64, its keys
  2 points further in. Cause: the original drew the rim as `borderWidth` on a fixed-size
  shell and gave the keys' padding to a child row as wide as the shell, so the rim lay
  over the padding; its thicker armed rim was an overlay. A box with `padding=8` and
  `border="2px solid …"` puts its content 10 points in, as CSS does, and a border whose
  width changes with state moves the content. Fix: a rim that takes no room,
  `box-shadow="inset 0 0 0 2px <colour>"`, with the original's padding.
- **A glow on a tiny LED is barely there.** Cause: a blur spreads a small source thin, so
  `box-shadow="0 0 7px …"` on a 5-pt dot is at most an eighth of its colour beside the
  dot, in Chrome and on every host alike; the original's halo was a larger disc blurred
  under the dot. A radial gradient instead draws a halo that is too big. Fix: Skia's
  `<Circle r={R} opacity={a}><BlurMask blur={σ} /></Circle>` under a dot of radius `r` is
  `box-shadow="0 0 <2σ>px <R − r>px <colour at a>"` on the dot: the spread grows the dot
  to the halo's disc. euxy's `R=4.5, σ=4, a=0.55` under a 5-pt LED is
  `box-shadow="0 0 8px 2px eu.glow"`, which matched the original's halo to within a
  few levels.
- **A bar's shadow casts a band over the strip below it.** Cause: the original cast the
  shadow from a dock that ran to the screen's bottom edge, under the tab bar, so its
  downward spill fell off screen; a route's content ends above the tab bar, so the same
  `box-shadow` spills onto the strip there. Fix: keep the shadow and clip its spill with
  `clip-path` past the box's top only (`clip-path="path('M 0 -40 L 2000 -40 L 2000 77 L 0
  77 Z')"` on a 77-pt bar).
- **A sheet sits a few points low, or ends short of the screen with its bottom corners
  showing.** Cause: a computed `navigationDetent` (`(screen height − 100) × 0.45`)
  guesses UIKit's maximum; and the original's `sheetCornerRadius` set the sheet's corner
  radius, which also seats a large sheet flat on the bottom edge, where an iOS 26 sheet
  left to the platform floats inset with the display's corners. Fix:
  `sheetAllowedDetents: [0.45]` is `navigationDetent="45%"`, `[1.0]` is `"large"`; and
  `sheetCornerRadius: 40` is `border-radius=40` on the route.
- **A sheet's content measures 0.96 of its authored size.** Not a bug: on iOS 26 a sheet
  resting below `large` floats, and UIKit draws its whole content scaled (402 pt laid out,
  386 drawn), the original's too. `layout` and `compare` say so (`route 3 is a sheet the
  platform draws at 0.96 …`); leave it, and never `scale` to undo it.
- **Slider rows are shorter than the original's.** Cause: React Native's `height: 28` on
  an `@expo/ui` slider did not bound the SwiftUI slider it hosts, which took about 32
  points; `height=28` on a ported `input type="range"` is 28. Fix: write the height the
  original's screenshot shows (UIKit's own slider, left unsaid, is taller than either).
- **A bar pinned above the tab bar casts its shadow onto the tab bar's strip.** Cause: an
  Expo `NativeTabs` screen draws under the tab bar, and the original's dock sat at the
  screen's bottom edge with the bottom inset (which includes the bar) as its padding: its
  background ran under the bar and the downward half of its shadow fell off-screen. An
  Exact tab's content ends at the bar's top (LLP 1123 C11), so that half shows. Fix: clip
  the shadow below the box, whose height you know:
  `clip-path="path('M -100 -60 L 4000 -60 L 4000 77 L -100 77 Z')"` on a 77-point dock.
- **Values beside an SF Symbol sit a few points further out.** Cause: expo-symbols'
  `SymbolView` with `size: 16` is a 16 × 16 box with the glyph fitted inside, so a narrow
  `chevron.right` had room on each side; `image "symbol:sf/…" font-size=16` is the glyph's
  own width. Fix: `width=16 height=16 object-fit="contain"` on the image.
- **The space between two texts in a row is gone.** `text "F2 · 53"` then
  `text " · usually kick"` showed `53· usually`. Cause: each text is a flex item, and CSS
  removes white space at the start and end of a line; React Native's `Text` keeps it.
  Fix: a `margin-left` on the second text the width of a space, or `gap` on the row.
- **An alert's caret takes the tab bar's colour.** euxy's rename prompt drew a black caret
  where the original's is blue. Cause: `tintColor` on `NativeTabs` tints the tab bar and
  the tab controller's view (react-native-screens sets both), so what is inside the tabs
  takes it and an alert, presented outside them, keeps the app's blue; the port put that
  black in the theme's `AccentColor`, which is the app's tint as an `AccentColor` asset
  is, so alerts took it too. Fix: match the original's scope: `accent-color` on the
  `tablist` and on each tab screen's root, not on the document's root (a root's
  `accent-color` is the window's tint, which alerts take), and `color` on a header's
  buttons. (`hintTextColor` on `Stack.SearchBar` is Android's only; react-native-screens'
  iOS search bar ignores it.)
- **A glyph sits at the left of its round button.** euxy's clear and dice glyphs and its
  BPM − and + sat 10 points left of centre in buttons with `align-items="center"
  justify-content="center"`. Cause: every React Native `View` is a flex container; a
  `button` and a `view` are blocks, so those two do nothing there (a button centres its
  content vertically on its own, as browsers do).
  Fix: `display="flex"` on the button or view.
- **`display="flex" align-items="center"` centres up and down, not across.** A ported
  `alignItems: 'center'` on a `view` left its icon and label at the left edge, centred
  vertically, and a `justifyContent` meant to space them down the screen spread them
  across it. Cause: an unwritten `flex-direction` is CSS's `row`; React Native's is
  `column`, so its `alignItems` is the cross axis across the screen. Fix: write
  `flex-direction="column"` where the original relied on its default, or use `column`,
  whose direction already is; keep `row` (or the bare `display="flex"`) where the
  original wrote `flexDirection: 'row'`.
- **A control sits at the top of its row.** euxy's Metronome segments, in a 52-point row
  with `align-items="center"`. Cause: the original's `Segmented` carried `alignSelf:
  'flex-start'`, and it centred only because the original wrapped it in a plain `View`,
  which the port dropped as noise. Fix: keep the wrapper (`view`), or drop the
  `align-self`.

**Shape data in the source, not at the top of `app.ts`.** A React Native app often
maps its whole catalog when the bundle loads. In `app.ts` that top level runs after
first pixel, and every answer waits for it: Brooks' `catalog.products.map(product)`
over a 2 MB JSON catalog took 314 ms in Hermes on an iPhone 17 Pro Max, where Bun
takes 60 ms. 220 ms of that was a derived list built for every product at load (`completeTheLook`, about
250,000 regex matches), where the original computes it for one product when its page opens.
Shape what a source answers in that source, or once on its first call, and check the first
answer's cost too, so the work is not just moved there. The journal (`agent.mjs ios logs`
after launch) names a top level slower than 50 ms. Where the top level cannot be made cheap,
`"typescript": {"placement": "worker"}` in `app.json` evaluates it on its own thread, at a
price: answers arrive `Later`, outside the action's transaction (LLP 1027.002 D1).

## Actions

- **A new tab’s child fails to start.** A desktop app can run 16 streaming children and hold 16 network streams at once. Share a child across documents when more than 16 documents need one. Use one poll carrying the changes for all documents (design tool, #1759).
- **A command-line run ends while the data module still works on a thread.** A terminal entry run once from a shell (`--print`, or stdout a pipe) exits
  when nothing holds it: no request in flight, no one-shot timer armed and no
  node `aria-busy` (LLP 1101.003 D2). A thread the module started after
  answering a send is none of these, so the run settles and prints before
  the work is done. Keep a node `aria-busy` from the send until the thread
  has finished, as the harness's live column does with `session.busy`
  (`apps/harness/terminal.contract`). (The harness's `--print`, 2026-11-12.)

- **A page's own state that `back` resets is reset when a sheet over the page closes.**
  Symptom: a page in edit mode stops editing when a sheet it opened (a picker
  route with `navigationPresentation="modal"`) closes with its Done. Cause: the
  editing state was the root's, reset in the root's `back` action so that leaving
  the page ended it; `back` also closes the route above the page, so the sheet's
  Done ran it too. What to do: make the page a component used under the stack's
  `for e in stack(nav) key=e.id` and give it the state. A child under `for` owns
  state keyed to its row, so the state is made when the route is pushed, stays
  while routes and sheets sit above it, and goes when the route is popped, as
  SwiftUI's `@State` on a pushed view does, and no navigation action resets it.
  (The Landscapes template's collection editor, 2026-11-07.) **Candidate
  diagnostic:** the root's `navigationBack` or `navigate` handler writing a state
  that only one route's view reads.

- **A Rust update takes the other arm of a `#[cfg(target_os)]` branch.** Where a
  replaced Rust module runs as wasm (iOS by default; `tiered` or `wasm` mode
  elsewhere), the update is the data crate built for `wasm32-unknown-unknown`,
  whose `target_os` is `"unknown"` and `target_family` `"wasm"` (`rustc --print cfg
  --target wasm32-unknown-unknown`). A `#[cfg(target_os = "ios")]` arm the binary
  ran is gone, and a `not(…)` arm or the `wasm32` one runs in its place. The bake
  accepts the branch, since the source digest reads every arm (LLP 1030 D3a,
  amended 2026-11-12). Branch only on `target_arch = "wasm32"`, as Markdown, Exact
  Live and Update Lab do for what has no worker or thread there. (A crate with
  `macos`, `ios` and `wasm32` arms, built for wasm32, ran the `wasm32` one;
  2026-11-12.)

- **A row cannot own a request.** A component that declares a resource or a
  mutation, used under a `for` over data or in a virtualized `list`, fails with
  `type-child-resource`; it may own them as a screen, a tab or an `if` arm.
  Declare the root's resource over the list, or the mutation in the root, and
  pass each row its answer or an action that sends it.

- **A derive read after the action assigns its input is the old value, with no
  warning.** With `derive count = items.length`, `items = next` then `found =
  count` reads the old list's count. A derive read in an action is the starting
  state's, as a state's read is, but only the state's read is warned of
  (`analyze-read-after-assign`; a derive is a settled value, LLP 1089 D3). Read
  what you assigned (`found = next.length`), and build the next record
  explicitly for a send, for example `DepartureState(current, at=current.at +
  600000, status="Delayed")`. Caltrain's activity update sent "On time" after
  incrementing its delay until it built that next record
  (`apps/caltrain/app.contract`, LLP 1126.001 WP9; expo/exact#649, 2026-11-15).

- **A name refused as reserved.** `none`, `some`, `true`, `false` and the expression
  words (`if`, `for`, `match`, `and`, …) cannot name a state, a parameter or a `let`
  (`syntax-expected-name`); nor can `length` name a function or action in a file
  that reads `.length` (`syntax-method-shadowed`; a shape's field may be
  `length`). Fix: another
  word (`count`, `steps`, `empty`). (euxy port, 2026-10-15.)

- **An action call also names a host command.** `setMode(value)` is ambiguous
  when an action is also named `setMode` (`syntax-call-ambiguous`). Rename the
  action and its bindings, for example to `chooseMode`.

- **A scalar resource cannot use `empty("idle")`.** `empty()` takes named
  fields only for a record shape; a string's `empty()` is `""`. Use a pure
  fallback function for a nonempty string. (`type-placeholder-fields`,
  reproduced while testing TypeScript failure parity, 2026-10-13.)

- **An `every(N, …)` task does not fire at mount.** Its first tick comes `N` ms
  after it starts, so state it fills is empty until then, after a test `reload`
  too: a "today" label or a comparison against it reads the stale or empty
  value. Fix: compute the value in a derive (from the `exactTime` source's
  `time.epochAtZero + performanceNow()`), or set it in the mount action, and let
  the task only refresh it. (Authoring bench, LLP 1087, t5-pomodoro, 2026-10-08.)

- **A marker that moves by `if` costs a view each move.** Symptom: an animation
  that moves a dot, a playhead or a selection ring from cell to cell several
  times a second keeps a phone busier than a hand-built UIKit screen. Cause:
  `if head == 0` around the marker destroys a node in one cell and creates one in
  the next at every move: a view made and dropped, its style applied, and a
  layout. Fix: keep the marker in every cell and move it by `opacity=(head == 0 ?
  1 : 0)` (with `transition="none"` where it must not fade), as a hand-built app
  toggles `alpha` or `isHidden`. Measured on euxy playing (sixty-eight step
  cells, eight moves a second, iPhone 17 simulator): 7.1 → 5.5 % CPU, median of
  four. (euxy CPU work, 2026-10-18.)

- **A token kept in an app data file.** Exact has a secret store, and it holds
  strings, not only keys: grant `secret.keep <name>` and use
  `store.set`/`store.get`/`store.forget` in an answer (the Keychain on Apple,
  origin-readable `localStorage` on the web; unencrypted files retained across
  launches on Linux). **Web refresh and session tokens need a server-set
  HttpOnly, Secure cookie:** follow [web sessions](recipes/web-sessions.md). The
  Signal clone kept its signal-cli bearer token in a plain config file because
  `secret.keep` read like the P-256 key store of LLP 1069.005. (2026-10-06.)

- **Expecting a secret write to re-ask unrelated resources or storage readers.**
  `store.set` and `store.forget` ask again only resources whose asks read the
  written secret name (never the writer's own answer). Keep independent caches
  under distinct `secret.keep` names so one answer's write does not cancel
  another's in-flight request. Resources that read files, SQLite, native calls,
  watched topics, or device facts are not invalidated by secret writes; refresh
  them via watched topics (LLP 1030.004 D2), `refresh`, or argument changes.

- **A superseded send's fetch rejects natively and completes on the web
  build.** A newer `send x = command(…)` replaces the pending one; natively
  (and in the web's wasm module realm) its `await fetch(…)` then rejects with
  a `FetchError` of kind `Aborted` though the request may have been sent,
  while on the web build (the JS target) the reply arrives and is dropped. Clear a busy flag or lock in a `finally`, and don't retry on
  `Aborted` (it would send twice); declare the mutation `queue` when every
  send's reply matters (LLP 1092). Until 2026-10-05 the continuation vanished
  natively, which held the Signal clone's sends forever (build 35).

- **`redirect: 'manual'` shows a redirect natively and hides it on the web.**
  Natively a fetch with `redirect: 'manual'` answers the 3xx with its
  `Location`; in a browser it answers an opaque redirect (status 0, no headers),
  and a `Cookie` header the app sets is dropped. An app's own OAuth sign-in
  that reads the authorization step's `Location` therefore works natively only:
  a web build sends that request from a server (`docs/contract-for-agents.md`,
  "An app's own sign-in screens").

- **An error listener's later fetch reaches the server from the web build
  only.** A fetch that a data module's `error` or `unhandledrejection` listener
  makes after an `await`, in a `.then`, or in its report's reply is sent on the
  web build, where the listener is the page's. Natively, only a plain HTTP fetch
  made in the listener itself is sent. The later one is refused with a line in
  `logs`: `fetch() called outside an answer: it was never run`, or `fetch()
  called after an error event's listener returned` (LLP 1175 D3, D7). On the
  web the listener also hears the whole page, and a request of its own that
  fails uncaught calls it again. Fix: fetch in the listener itself, before any
  `await`, and catch the failure ([recipe](recipes/report-errors.md)).
  (Scratch app under `agent macos` and `agent web`, 2026-11-14.)

- **Repeating timers fail in data modules; ambient clocks skip bake.**
  The build refuses direct and literal-bracket calls to `setInterval`,
  `requestAnimationFrame`, and `requestIdleCallback` by file and line, and
  every executor refuses them at runtime (use `setTimeout` inside an answer or
  a Contract `task`). `Date.now()`, `new Date()`, `performance.now()`, and
  `Math.random()` work against the host's deterministic clock and seeded
  substream (LLP 1195.000 D2), but exclude the resource from launch bake and
  SSR caching and log `[ambient-clock]`. Pass `exactTime()` or
  `performanceNow()` from Contract for reactive, baked, or SSR-cached values;
  under Bun unit tests, pass `--preload ./scripts/test-clock-preload.mjs`.

- **An npm package builds, then fails at runtime on sockets or repeating timers.**
  The build checks the app's own modules for forbidden timers; a package's use
  of sockets, repeating timers, or browser globals may only surface when it
  runs. `convex`'s reactive client (`ConvexClient`, `BaseConvexClient`) opens
  its own socket and arms timers no answer owns: use `@exact/convex`
  (`bun exact.mjs docs convex live queries`). For `ConvexHttpClient`, pass
  `{ logger: false }` so its default logger does not draw ambient
  `Math.random()` and exclude the resource from launch bake and SSR caching.
  Drive a new package once (`agent web "clock data" logs`) before building on
  it. (LLP 1157 §1, 2026-11-10.)

- **A drive against a real backend: the second launch's writes are refused or
  ignored.** A write returns a 4xx duplicate-key error (for example,
  `Idempotency-Key` reused) or replies ok without changing data (as on a real
  Convex deployment). Cause: under the driver `crypto.randomUUID()` and
  `crypto.getRandomValues()` draw a repeatable stream from the launch seed
  (`--seed`, `1` by default), so every launch generates the same idempotency
  keys, request IDs, client mutation IDs, or Convex session IDs; `logs` notes
  that random draws are seeded on the first draw. Fix: pass a fresh `--seed`
  per launch (`agent macos --seed 7 …`), or drive against a local stand-in
  (`bun exact.mjs docs convex live queries`). Launches outside the driver draw
  system entropy. (LLP 1157 §6, 2026-11-10.)

- **A sign-out that also fetches leaves Convex signed in.** `cx.setAuth(undefined)`
  and then a `fetch` (an auth provider's sign-out) in one synchronous mutation
  source: the runner refuses it (`a mutation cannot both send on a socket and
  fetch`), so its `Authenticate` never leaves and the socket stays the
  person's. Cause: `setAuth` sends on the socket. Fix: an `async` source that
  awaits the fetch, then calls `setAuth`. The module gives no answer and runs
  no mutation as the wrong person meanwhile (`bun exact.mjs docs convex live
  queries`). (expo/exact#54, 2026-11-12.)

- **An upload of a picked file under the agent fails only when it runs.** The
  `pick` succeeds, and the upload's `exactBodyFrom app:/…` fails with `storage
  is unavailable in agent mode unless the drive names a scratch store`: a
  picked file is a copy in app storage, which a web drive has only with
  `--storage <name>`. Fix: name one on any drive that uploads what it picks.
  (expo/exact#54, 2026-11-12.)

- **A helper action does not see what its caller just assigned.** `sel = next`
  then `follow()`, with `follow` reading `sel`, would read the old `sel`: a call
  is its callee's statements in the caller's one commit, and every statement
  reads the state the action started with (LLP 1089 D2). The compiler warns of
  the read (`analyze-read-after-assign`, naming both lines; a warning since LLP
  1035.005.002 C2, as the same read in the action's own body is). Fix: pass the
  value the helper should see, `follow(next)`, or a `let` bound before the
  assignment for the old one. (Spreadsheet F21 and Files F27 diaries, where a
  copied block was the workaround.) In the action's own body the same read is
  the same warning: `now = performanceNow()` then `if now >= endsAt`
  tests the last tick's time (focus-timer's phases changed 250 ms late in two
  bake-off rounds). Fix: `let stamp = performanceNow()`, `now = stamp`, and read
  `stamp`.

- **A delete or save is lost when the page reloads right after it.** An action that
  `send`s a write and navigates away in the same commit passes every test, but a
  browser reload in the next ~100 ms comes back without the write. Cause: the write
  is the data module's, and it is done only when its mutation answers; the reload
  ends the page first. Fix: navigate in the mutation's `then`, which runs once the
  write has answered. (Authoring bench, LLP 1087, a2-contacts and t2-todo, 2026-10-05.)

- **A URL opened in a mutation's `then` may open no window on the web.** An
  action that awaits a request (a checkout session, a share link) and then runs
  `openURL(url, id)` hears `failed` once the press is a few seconds old, opens
  nothing, and the journal says `openURL refused: https: outside a press …`.
  Cause: a browser's pop-up blocker opens a new tab only inside a press (HTML's
  transient activation), and a `noopener` open cannot say whether it did, so
  the web asks the browser only inside one. Fix: when `id`'s `change` hears
  `failed`, show the URL as a link the person presses, or open it with
  `target="_self"`. In a drive a `tap` is a press, and the drive's `clock` does
  not age it: the browser counts real seconds. Native hosts have no such rule.
  (expo/exact#3714.)

- **Import a module event where its attribute is written.** After `use reading
  as tagEvent from "@exact/nfc"`, write `main tagEvent=tagRead` on the root.
  The attribute uses the imported name; `reading=` is unknown unless imported
  under that name too. A local state, derive, action or loop binding named
  `reading` does not hide the imported event from an attribute.

- **Repeating with `pause` mutations.** A `then` cannot send its own mutation
  (`analyze-then-self-send`), and two mutations whose `then`s send each other
  are the same loop. To repeat while a condition holds, use a task with `when`
  and `every`. See "Repeating while a condition holds" in the guide.

## Sound

- **A local speech recognizer may still need a language download.**
  `speechRecognitionStatus.local` describes the engine, not its installed
  languages. Gate recognition on `speechRecognitionAvailability` and offer
  `installSpeechRecognition` when it answers `downloadable`. Recorder hid
  Download behind `not speech.local` on an iPhone whose `en_KR` model was
  missing. Refresh availability after installation. (LLP 1133.020.)
- **An audio player is silent in iPhone Silent mode.** The default audio
  session is `ambient`. An app whose purpose includes media playback should
  set `"audio_session": "playback"` in `app.json`, as Recorder does. For sound
  over another app's audio, `"playback-mix"` also ignores the switch on iOS and
  tvOS while mixing without ducking. On the web, page initialization applies
  `ambient` and `playback` as given and maps `playback-mix` to `ambient`, which
  obeys the switch in WebKit. This also applies to pages with only `video`,
  `audio` or GPU audio, where the Audio Session API exists. Raising the media
  volume alone does not override Silent mode. (LLP 1096 D8.)

- **A scheduled sound plays after Stop.** A sequencer that schedules each step
  ahead (`playSounds(…)` with a future `at=`) keeps sounding the hits already
  scheduled for a beat after the Stop press. Cause: a voice is the runner's once
  its commit stands; a state change does not unschedule it. Fix: call
  `stopSounds()` (or `stopSounds(group=…)`) in the stop action: it stops what
  sounds and cancels what waits (`by cancelled`). (Drums adoption, LLP 1096 D13.)
- **The first sound on the web is silent.** A sound a page plays on load, or
  from a timer before anyone has pressed anything, is dropped and journaled
  `sound blocked: the page has had no user activation`. Cause: browsers start
  audio only after a user activation. Fix: start sound from a press (its own
  commit plays), or accept that a timer's sounds begin after the first tap or
  key. Native hosts have no such rule. (Trivia F5; LLP 1096 D7.)
- **A sequence's first hit is late when the first timer tick plays it.** A
  gated or new `every(25, tick)` first fires 25 ms after it starts, so a downbeat
  left to the tick is 25 ms late. Fix: schedule the first window from the press
  itself (`playSounds(hitsBetween(song, performanceNow(), performanceNow() + 100))` in the start
  action), then each tick the next (`[scheduledTo, performanceNow() + 100)`). (Drums; LLP
  1096 D3.)

## Media session

- **A remote pause leaves a bound `paused` false.** The lock screen's or a media
  key's pause pauses the element; an app that binds `paused` and does not mirror
  the element's `pause` event still holds `paused = false`, so its play button
  and its next commit disagree with the player. Fix: `pause=hostPaused
  playing=hostPlaying`, each setting `paused`. (LLP 1098 D3.)
- **The lock screen's skip is not your action's.** The lock screen shows
  `seekbackwardOffset`/`seekforwardOffset` (default 10), not the number in
  `seekforward=skip(30)`. Fix: keep the two equal, or take the record and seek
  by `d.seekOffset`. (LLP 1098 D2.)
- **On iOS a media session needs a playback session and background audio.**
  `build.mjs --ios` refuses a `metadata=` without `"audio_session": "playback"`
  and `"audio"` in `host.ios.backgroundModes`: the lock screen shows only a
  non-mixable playback session's media, and audio stops at the lock without the
  mode. `"playback-mix"` does not qualify. (LLP 1098 D8.)

## GPU surfaces

- **Moving many positioned views with a camera is expensive on macOS.** On an
  M5 Max, the counter-only scene averaged 4.61 million retired instructions per
  display-link step across two runs. Adding 100 stationary, absolutely positioned labels with `font-size=9`
  brought that to 6.35 million. Changing their `left` each step used 84.43 million.
  After subtracting the counter-only scene, each label averaged about
  17,000 instructions per step standing still and 798,000 moving.
  Moving an already mounted label cost about 781,000 extra instructions. The Apple
  host sends an unchanged paragraph before the label’s frame update. AppKit can
  also redraw an unclipped layer-backed view when only its origin changes.
  For plain columns with `width=20 height=20`, each averaged about 4,000 instructions
  per step standing, 220,000 moving with `left` and 210,000 moving with `translate`.
  For marks that follow a camera in bulk, draw
  them in a GPU surface or let the surface place each canvas child (`ChildrenMode::Each`).
  (macOS 27.0.1, #1762, [measurement procedure](testing.md#measuring-to-optimize-tests), LLP 1014 D5.)
- A GPU board and grid can bind their own tokens with `surface=board(color("surface.board"), color("board.dot"))`. A transparent clear over a token-painted view also works for the board.

- **A record's named fields reach the wrong surface arguments.** Records cross
  into a GPU surface by position, not by field name. Import the package's
  shapes (`ModelNode` and `ModelHotspot` for `@exact/model-viewer`); if you
  declare a shorter shape, keep its fields in the package's declaration order.
  (Model viewer's record parsing tests, LLP 1133.039 D1.)
- **A model viewer stops a page scrolling over it.** A canvas that takes input
  owns every touch and wheel in its box. `cameraControls=true` reserves that
  input at mount; `disableZoom=true` does not return the wheel to the page.
  Leave controls unsaid for a passive model, or room beside an interactive
  one for scrolling. Changing mode needs another canvas mount, as in the
  [scrolling fixture](../packages/model-viewer/test/fixture/scrolling.contract).
  (Model viewer scrolling drives, LLP 1133.039 D9.)

## Input

- **A keyboard shortcut does nothing.** Two causes, both as on the web.
  `aria-keyshortcuts` belongs to a node that must be on the screen: a button with
  `display="none"` (a "hidden" shortcut holder) is not, so its key never fires; give
  the key a visible control (a status line of keys, as the LLP reader's) or handle
  it in a `key=` handler. And Shift is part of the shortcut: `n` is the unshifted
  key, a capital `N` is `Shift+N`, so write `aria-keyshortcuts="Shift+N"` for it (in
  a terminal too, where a typed capital is reported as `Shift+N`).
- **Plain `Enter` or `Space` activates the last clicked button instead of
  another button's `aria-keyshortcuts`.** On the web and painted hosts (Linux,
  Windows, Android), clicking a button focuses it; while focus stays on a button
  or other control that `Enter` or `Space` activates, those keys activate that
  control rather than firing another button's `aria-keyshortcuts="Enter"` or
  `"Space"`. Put `retainFocus=true` on the button or on an ancestor container
  (such as a toolbar row): it applies to the element and everything under it,
  while text inputs inside still take focus. (expo/exact#2592.)
- **Enter in a dialog's field closes the dialog, and it opens again.** On the web
  a closed dialog returns the focus to the element that had it when the dialog
  opened, usually the button that opened it. When a `key` handler's `close(id)`
  does that, the browser finishes the same key press there: Enter presses the
  button. Chromium, Firefox and WebKit all do it; WebKit on macOS focuses no
  button on a click, so there it shows only when the keyboard opened the dialog.
  A handler's `focus(id)` does the same: the character is typed into the newly
  focused field. Call `preventDefault()` in the branch whose action replaces the
  key's default, as the [combobox recipe](recipes/combobox.md) does before it
  chooses on Enter. A test on Linux does not show it: there Enter presses nothing
  and the character goes to the field that heard the key. (The docs site's
  search, 2026-12-03.) **Candidate diagnostic:** a `key` action that reaches
  `close`, `showModal` or `focus` on a path with no `preventDefault()`.
- **The system's menu opens over the app's own on a right-click.** On the web and
  macOS, and on Windows over a text field, a `contextmenu` action hides the
  browser's or the system's menu only by calling `preventDefault()`, as a DOM
  listener does; an action that draws its own menu calls it. A `contextPopover` on
  the node hides that menu without the call. (expo/exact#2778.)
- **A `Meta` shortcut does nothing on Windows.** Every host matches a chord as
  written, and on Windows `Meta` is the Windows key, whose chords the shell takes
  (Win+N is Notification Center), so `"Meta+N"` alone never fires there. List the
  Control chord beside it, `aria-keyshortcuts="Meta+N Control+N"`. In an app with
  a Windows host (`host.windows` in `app.json`, or a `windows/` crate) the build
  warns: `analyze-shortcut-meta-only` names the chord to add, and
  `analyze-shortcut-windows-reserved` a chord Windows keeps for itself (Alt+Tab,
  Alt+F4, Alt+Space, Control+Escape, Control+Shift+Escape, Control+Alt+Delete).
  (LLP 1115.004 D9.6.)

- **A hold's `pointerup` never arrives.** Handle `pointercancel` when the system
  takes the contact. A node removed from the tree while it holds a pointer hears
  nothing more of it, and no node takes its place: a node rendered where it was,
  or under the pointer, hears none of that pointer's events (LLP 1005). For a
  drag that re-renders what it drags (such as moving a card between two lists),
  put `pointerdown`, `pointermove`, `pointerup` and `pointercancel` on an
  ancestor that stays mounted through the drag and none on the nodes the drag
  re-renders (a row that stays in one keyed `for` keeps its node across a
  reorder; for list reordering, use `reorderFor`).
  **Candidate diagnostic:** the runtime could log a dropped up in development.
- **A `heightDragFor` handle does nothing.** Its target must be the handle's
  unique strict ancestor with that `id`, with `box-sizing="border-box"` and a
  finite nonnegative point height (`height=200`, or a number binding).
  The CSS default is content-box; a percentage, `auto` or an omitted height also
  prevents binding. The handle and its ancestors must also be displayed,
  enabled and non-inert (`kernel/src/motion.rs`). The compiler warns with
  `lower-height-drag-ineligible` when it can prove a requirement fails, naming
  the element and repair. Computed values remain runtime checks.
- **A `transformDragFor` handle does nothing.** The binding resolves only for a
  strict shape (`kernel/src/transform.rs`). The compiler warns with
  `lower-transform-drag-ineligible` when it can prove a target, clip or path
  violates that shape, naming the element and repair. Dynamic values and host
  geometry remain runtime checks; the agent's transform-drag command reports
  "no photo binding" when those fail. The target, the handle's one
  ancestor with that `id`, must be a plain view (`column` or `box`) with
  `width="100%" height="100%" box-sizing="border-box"`, no padding, border,
  margin or offsets. Its direct parent must also be a plain view, with
  `overflow="hidden"` on both axes and no padding or border. The handle and every
  ancestor must be displayed, enabled and non-inert; all except the target must
  be untransformed. (Signal Clone, build 11: the photo viewer lacked
  `overflow="hidden"` and `box-sizing`.)

- **A field normalized while the person types fights the typing.** A `task … when
  people != "${count}"` (or a timer, or an `input` action) that rewrites an
  emptied field to `"1"` lands between keystrokes: clearing the field and typing
  `3` reads `13`, for a person as for a test. Fix: keep the raw text while
  editing and normalize in `change` (Enter or blur), as the guide's "Editing a
  value: the field's contract" shows. (Authoring bench, LLP 1087, t1-tip,
  codex, 2026-10-07: per-person share 8.85 for 3 people, because the field read
  13.)
- **A field's `change` fires when a tap elsewhere blurs it.** A dialog that adds
  a word on `change` adds it the moment the person taps a duration or another
  control, before they meant to submit. Cause: `change` is the commit event, and
  a text field commits on Enter and on blur, as in HTML. Fix: submit on `submit`
  (Return, a form's button) and keep `change` for normalizing the draft.
  (The Bluesky clone's muted words dialog, 2026-10-08.)
- **Skipping an assignment keeps the rejected text visible.** A live filter
  assigns the accepted value on every edit, including
  when it equals the previous value. An action that only validates, or a data
  layer that suppresses the assignment, leaves the draft in place. Keep raw
  text in state for a number that can be half-typed, then parse on commit.
  See "Editing a value: the field's contract" in the guide.

- **A checkbox bound to a resource field does not tick until the save answers.** With
  `checked=form.terms change=editTerms`, where `editTerms` sends a mutation that
  `refreshes form`, a click shows the box unchecked again while the save's answer is
  out and checked only when the refreshed answer lands, so a slow store shows no tick,
  and a test that clicks and reads `checked` before the answer fails. Cause: every host (both web targets, iOS,
  macOS) re-sets the box to its binding, `form.terms`, which is still `false` until
  the answer. Fix: give the mutation `refreshes form` and export an `overlay` that lays
  the pending save over `form`'s answer (the agent guide's "Optimistic writes: the
  overlay"), so `form.terms` reads the new value from the click until the refreshed
  answer has it; or bind the box to state the
  action writes at once (`terms = value`, then `send`), seeded from the saved record as
  a form does. (Authoring bench, LLP 1087, codex17 t7-wizard, 2026-10-05; the overlay
  checked on the web with a save that never answers, 2026-10-09.)

- **A long unbroken word runs off its box.** A 500-character word, a URL or an ID in a
  message overflows its card on every host, where UIKit's label would break it. Cause:
  Exact keeps CSS's `overflow-wrap: normal` (LLP 1001 bit 90; ruled 2026-10-20). Fix:
  write `overflow-wrap="anywhere"` on a text that may hold one (the chat recipe's bubble).
  `break-word` breaks it only in a text with its own `max-width`, not one in a bounded column
  (a bubble with its time under it), since it adds no break to min-content (CSS Text 3 §5.5).
  (Round 23's and round 32's chat-rooms.)

- **A test `drag` is a touch unless `mouse` is set.** `tap "chart" drag 20 0`
  is a finger (`pointerType` `touch`) on the web, Android, Linux and Windows, so
  a `pointerup` that treats a touch as the finger leaving clears the hover the
  next assertion still wants. Fix: on touch-up, end the drag and leave the hover,
  or write `mouse` for the left button. iOS refuses `mouse`; macOS drags with
  the mouse anyway ([authored tests](contract-grammar.md#authored-tests)). (Stocks diary: the chart
  readout unmounted, about 10 minutes, 2026-10-04.)
  A finger on a box with its own pointer handlers also needs
  `touch-action="none"` when that box should own the drag: otherwise the browser
  may scroll and send `pointercancel`, ending its moves. The web drag reply names
  observed cancellation and scrolling, with the named node’s `touch-action` and
  the effective intersection through its ancestors at contact start. Changing
  `touch-action` in that touch's `pointerdown` does not change the browser's
  decision. On iOS, UIKit decides when the pan is recognized, so that write
  applies there. For the same behavior on every host, set `none` before the
  touch starts. `drag … mouse` exercises the mouse path.

- **A `pan` hears nothing from a finger on the web.** A drag with
  `tap <id> drag dx dy` (or a real touch) moves nothing and logs nothing. Cause:
  without `touch-action="none"` on the pan's box the browser takes the touch for
  scrolling and the pointer events are cancelled. Fix: `touch-action="none"` on the
  dragged box (only that box, so the page still scrolls from elsewhere). (Authoring
  bench, LLP 1087, t4-kanban: about 15 minutes, 2026-10-04.) **Candidate
  diagnostic:** the compiler could warn on a `pan` without `touch-action`.

- **`swipe-follow="left"` is not swipe-to-delete.** A row given `swipe` with
  `swipe-follow="left"`, or built from `pan`, `panrelease` and `translate`, follows the
  finger and runs one action when it lifts, but reveals no Delete button and is not the
  platform's swipe action. Fix: `delete=remove(item.id)` on the list's row (`contract
  vocab swipe`): on iOS UIKit's own swipe action, which a full swipe performs. Cause: a
  swipe the node follows is the reply gesture's (a message bubble), one action at the
  gesture's end.
  Actions other than Delete are a swipe row written by hand (the next pitfall).
  (Ledger2 DIARY, "Needed: swipe gesture", about 15 minutes, 2026-10-04.)

- **A hand-written swipe row shows its buttons under the row, and nothing swipes.** iOS
  refuses the swipe and `logs` says why (`swipeContent on #11 is refused: swipeContent
  "row-0-1" is 402x74, not the row's 402x94.3333 border box`). Cause: the swipe `scroll`
  puts its content and action buttons side by side only when it is laid out as a row. A
  grouped list's section makes each of its rows one; anywhere else a scroll with no
  `display` is a block and stacks the buttons under the content. A `list` whose
  `section` has no `appearance` is neither a grouped list nor a list of cells, so its
  rows are drawn as written (warning `lower-list-section`). Fix: give a list with
  sections `appearance="auto"` (`listStyle="plain"` for a plain list's look), or drop
  the `section`; then a Delete the platform draws is `delete=` on the row (`contract
  vocab swipe`). (Guard-rail evaluation, Duo Notes, 2026-10-17.)

  Write a swipe by hand only for other actions (Pin, Flag, a leading action, several)
  or a Delete `delete=` cannot say, with `display="flex"` on its scroll. Its rules:
  - iOS refuses a row whose content is not exactly the scroll's size; a border on the
    scroll shrinks the content, so put a hairline on the content (Splitter DIARY,
    rough 10). A grouped list's row is exempt (its list cell swipes), but there
    `width="100%"` on the scroll runs past the card by the section's inset and clips
    the content's last control on every host: write no `width` on it (grocery-list
    DIARY, issue 2, round 3).
  - An action button indented as the `scroll`'s sibling, not its child, is no swipe
    action: iOS refuses the row and the web draws the button as a second line (warning
    `lower-swipe-wiring`; grocery-list, round 12).
  - UIKit draws the actions in its own shape and size (round on iOS 26 and later) with
    each button's background colour and a snapshot of its content, not the painted box
    (euxy port, 2026-10-15). To keep the paint, give every control the row names
    `appearance="none"`: the row keeps its snap scroll, the full swipe, one row open at
    a time and the actions VoiceOver reads (`apps/messages` paints its own circles in
    hex and is no model for the rest).

- **A swipe the node follows (`swipe-follow`) hears nothing from a finger on iOS.** A mouse
  drag fires it on the web and macOS, in a drive and in a test, while a real touch on an
  iPhone does nothing. Cause: with `touch-action` at `auto` a horizontal pan is the
  platform's, as in a browser, so the swipe never begins. In a painted content region's
  picture a row with a `swipeIndicator` child or a resting transform also stays still,
  since the picture's route follows only a row with neither. Fix:
  `touch-action="pan-y"` on the swiped node, which leaves vertical scrolling to the
  page. The bubble follows the finger with or without a `transition`; the one
  Messages gives it, `transition="translate -exact-spring(300, 30, 1)"`, springs it
  back after the lift and does not arm the gesture
  ([Swipe to reply](contract-for-agents.md#swipe-to-reply)). (Chat2 DIARY, about 20
  minutes; reproduced with `agent ios --touch platform`, 2026-10-04.) **Candidate
  diagnostic:** the compiler could warn on a `swipe-follow` without `touch-action`, as on a `pan`.

- **A dragged piece snaps back, lands on the wrong square, or a tap moves it.** A
  board has no drop target; build the drag from the pointer events (Chess DIARY,
  about 30 minutes; this recipe driven on the web and macOS, 2026-10-04):
  - Each square takes `pointerdown`, `pointermove`, `pointerup` and
    `touch-action="none"` (a finger otherwise scrolls and the events are cancelled).
  - The square that took the `pointerdown` holds the pointer: its `pointermove`s and
    its `pointerup` come wherever the pointer goes, with `offsetX`/`offsetY` measured
    from that square. The drop square is the held one's column plus
    `floor(e.offsetX / cell)`, and its row plus `floor(e.offsetY / cell)`.
  - Start a drag only past a threshold (`dx * dx + dy * dy > 64`), so a tap stays a tap.
  - Draw the ghost as a later sibling of the squares inside a `position="relative"`
    board (`position="absolute"`, `pointer-events="none"`): `z-index` orders siblings
    only, so a ghost inside a square cannot float over the next one.
  - Keep the piece in its square while it is dragged, dimmed with `opacity`.

  ```text
  action down(i: number, e: PointerEvent)
    from = i
    dragging = false
  action move(i: number, e: PointerEvent)
    if from >= 0
      dx = e.offsetX - half
      dy = e.offsetY - half
      dragging = dragging or dx * dx + dy * dy > 64
  action up(i: number, e: PointerEvent)
    if dragging
      drop(from, from + floor(e.offsetX / cell))
    from = -1
    dragging = false
  ```
- **A write left running after a source answers can be lost on iOS or macOS.** The
  web kept it; the native host did not, and a list was empty after a relaunch. Cause:
  the native data executor advances a source's promises while an answer waits on
  them. A `promise` started and not awaited (a fire-and-forget SQLite write) can
  stay unfinished, and storage steps wait for earlier requests even while resource
  fetches overlap. Fix: await the write before answering, or carry it in a
  request of its own that the view sends (a `flush` source called with the change).
  (Authoring bench, LLP 1087, t2-todo on iOS: about 20 minutes, 2026-10-05.)

## Driving and testing

- **A screen works under `clock data` but, on a device, reads one resource's
  placeholder after another has answered.** Sources answer in no fixed order,
  and a test that waits for all of them never sees the moment between. A view
  that made a list from `window` once `live.active` was true made it from
  `window`'s `else empty()` (an `estimated-item-height` of 0) when `live`
  answered first, and the runner refused it. Reach that state with `hold source
  feedWindow` leading the test: `window` stays pending in its placeholder while
  `liveRow` answers, and `release source feedWindow` publishes the kept result
  (native hosts; [grammar](contract-grammar.md#authored-tests)). (expo/exact#3073.)

- **`bun test` fails on an `@exact/*` import with `Export named '…' not found in module '…/exact.json'`.**
  Capability packages export `./exact.json` from `package.json`, and Exact's build generates their
  TypeScript binding from that declaration. Outside Exact's build, register `mock.module` (throwing on
  any unfaked function so it names the package and says to fake it) before `await import('./app.ts')`,
  or in a `--preload` file ([recipe](recipes/unit-tests.md)).

- **`packages/speech-recognition/test/drives.mjs --help` runs the web drives.**
  That short package script has no help mode, so an unrecognized first argument
  leaves its default platform in place. Pass a platform and optional drive number,
  for example `ios --only 6`, or read the script before invoking it.
  (Speech transcription rebase, 2026-11-15.)

- **An Android APK drive needs an awake, unlocked screen.** The relay checks and
  wakes it and dismisses an insecure keyguard before launching. A secure lock
  screen fails at once: unlock the device and run the drive again. A readiness
  timeout includes the screen state observed before launch. Headless drives do
  not need the display. (expo/exact#365; covered with stubbed adb calls.)

- **A production bake does not open an agent socket.** Its baked
  `embedded.trust="production"` makes the host ignore `EXACT_AGENT` and
  `EXACT_AGENT_*`, including `EXACT_AGENT_SOCKET` and `EXACT_AGENT_LIVE`,
  with a message on stderr. Check the binary's `--exact-receipt` and use a
  development bake for an agent drive. A release benchmark needs its own
  probe or ordinary input. (LLP 1069.007 D2; M10 cut 2, 2026-10-31.)

- **A temporary import fixture says a sibling `use` leaves the app directory.**
  Canonicalize its directory before passing the entry path to the compiler. On
  macOS, `/var` aliases `/private/var`; mixing those paths makes the containment
  check reject the sibling. (`contract-property-cone`, 2026-10-28.)

- **A timer has fired before the next assertion although the test has no clock line.**
  The test driver advances one millisecond per mutation request after each step,
  including requests answered synchronously and those issued by an automatic advance.
  Read the expansion's `.events` file from `contract verify` when checking a timer's
  exact deadline. An input and its continuations land before those advances.
  (LLP 1151 delivery; `mutations/then` and `queue-then`, 2026-10-28.)

- **An HDR gradient samples as 1, or a visible box shadow samples as black.**
  Apple's agent samples through `CALayer.render(in:)`, which does not reproduce
  every compositor effect. On iOS 27, a native `CAGradientLayer` from 1× to 4×
  white also captures as 1, and layer shadows disappear from that capture.
  Compare the layer's colors and range with UI Gallery's UIKit reference,
  then inspect the displayed screen through iPhone Mirroring. A float capture
  alone cannot judge those effects. (UI Gallery, iPhone 16 Pro, 2026-10-27.)

- **A build's refusals do not say "error".** A compile refusal prints as
  `app.contract:5:13 [lower-attr-value] symbol \`warning\` is not a role; …` and the
  build exits 1, so a check that greps the output for `error` passes a build that
  failed. Judge a build by its exit status (`bun host/web/build.mjs`, `bun
  host/apple/build.mjs`). (Excord port, `symbol:warning`, LLP 1142 D7, 2026-10-25.)

- **The first text read in a newly built Mac app takes a minute or more.** Vision's
  text recognizer is compiled for the Neural Engine per app binary
  (`ANECompilerService`, which a `sample` of the app shows as `_ANEClient
  compileModel`), so a drive's first `detectText` after each build waits while the
  later ones answer at once. It looks like a hang. Give the first read several
  `clock data` ops, or keep one fixture between runs
  (`EXACT_VISION_FIXTURE`, `packages/barcode-detection/test/agent.mjs`). (LLP
  1133.027, 2026-10-26.)

- **A host timing bug on iOS is chased with `NSLog` and rebuilds of Exact.** A
  development build already journals what the host did: `logs` has `host:` lines for
  navigation (`willShow`, `didShow`, and whether the app, UIKit's Back or the edge swipe
  started it), sheets presented and dismissed, autofocus applied or skipped with what holds
  the focus, the keyboard, and the status bar's style. A run driven by hand prints them to
  `xcrun simctl spawn booted log stream --level debug --predicate 'subsystem == "dev.exact"
  AND category == "host"'`, and the rest of the journal under `subsystem == "com.exact.app"
  AND category == "journal"` (`--level info`). Read them before patching the host (LLP 1143).

- **Repeated macOS `s.type("composer", text)` calls replace earlier text.** The
  string form sets the whole textarea: AppKit selects all, then inserts the supplied
  value. Even one character per call is replacement, so `" suffix"` does not append
  to the existing prompt. Keep strings for whole-value setup. For incremental ASCII,
  first verify the actual native selection is collapsed at the intended insertion
  point, then send keys, including `Space` for a space:

  ```js
  await s.type('composer', 'seed'); // Replace the whole field.
  // Verify the native caret is at source offset 4 before appending.
  for (const character of ' a') {
    const reply = await s.type('composer', {
      key: character === ' ' ? 'Space' : character,
    });
    assert.equal(reply.delivery, 'platform');
  }
  ```

  Wait for the app's accepted source after each key: `"seed "`, then `"seed a"`.
  Assert one accepted-input serial increment per character and an unchanged owner;
  the final value or a delivery receipt alone does not prove incremental input.
  This ASCII example does not exercise IME composition. (T3 composer acceptance,
  2026-10-19; [AgentMac.swift](../host/apple/Sources/ExactKit/Mac/AgentMac.swift),
  textarea branch of `type`; [public driver](../scripts/agent.mjs), `type`.)

- **A compiler fixture silently tests its helper instead of `App`.** The first
  component is the root; the name `App` has no special meaning. Put the root
  before its helpers. (SVG `use` warning's component-expansion test, 2026-10-17;
  `contract/syntax/src/inline.rs`, `expand_with_sites`.)

- **An alert's action has not run by the next step on iOS.** `tap "remove-confirm"`
  then `clock data` finds nothing removed, though a drive shows the press. Cause:
  UIKit runs an alert button's handler after the alert has gone, a transition the
  tap does not wait out. Fix: `clock settle` after tapping an alert's button (and
  after the action that shows it, before tapping in it), as `apps/shelf`'s tests do.
  (Shelf recipe, 2026-10-10.)
- **An alert's buttons and the tab bar ignore `axe tap` on iOS 27; the app looks stuck.**
  An action sheet a long press opened stays up whatever is tapped, a rename prompt
  with it, and a first tap on a tab after launch does nothing, while the app's own
  buttons answer. Cause: UIKit's controls (`UIAlertController`'s actions, the tab bar's
  items) do not take AXe 1.8.0's zero-length tap, neither its default style nor
  `--tap-style physical`; the app is not stuck. A prompt the Sequencer's menu opens
  ignores it the same way, so the long press is not the cause either. Fix: a touch
  held for a tenth of a second, which each of those took at once: `axe touch -x … -y
  … --down --up --delay 0.1`; or real touches with the agent, which taps an alert's
  buttons by `testId`: `bun exact.mjs agent ios --touch platform "tap <row> down"
  "tap hold 900" "tap up" "clock settle" "tap <button testId>"`. (euxy ports 16 and 17,
  2026-10-18 and 2026-10-20: the Patterns long-press sheet, measured on a dev build.)
- **A deep link in a drive is `"type <root> euxy://p/…"`, not `simctl openurl`; a
  blind tap where iOS's "Open in …?" alert was dismisses the sheet the link opened.**
  `xcrun simctl openurl` asks "Open in …?" only sometimes (the first link after the simulator boots, in
  one run); otherwise the app opens the link at once. A drive that then taps where
  the confirmation's Open button would be (`axe tap -x 275 -y 474` on an iPhone 17)
  taps the dimmed screen just above the 45 % `navigationPresentation="modal"` route
  the link presented, and UIKit dismisses that sheet and pops the route, as it would
  for a person (a `dialog` sheet closes on that tap only with `closedby="any"`). Fix: check for the confirmation with
  `axe describe-ui` and tap Open by its label only when it is there; in a drive,
  `"type <root> euxy://p/…"` delivers the link with no confirmation at all. (euxy
  port's "Added to Library" sheet, Release build, 2026-10-18.)
- **`xcrun simctl ui <udid> appearance dark` does not darken an agent drive.** The
  driver sets the media preferences itself. Fix: `"prefer prefers-color-scheme dark"`
  as the drive's first operation. (Shelf recipe, 2026-10-10.)

- **Asserting a boot loading state against a live backend is a race.** The
  real reply lands on real time, and under load it can arrive before the first
  `expect`, so `expect tree has "loading"` passes once and fails once. Assert
  loading against a stand-in server that answers late, never by racing the real
  one; `fail fetch` (LLP 1103) tests the error state and its retry, not loading.
  (Authoring bench, LLP 1087, t3-recipes, Studio, 2026-10-08.)

- **On the web, a save still in flight when the tab closes is lost.** A
  `storage.fs` write is one IndexedDB transaction, and the browser drops a
  transaction still running when the page goes away (an immediate close after
  Enter lost it 4 of 4 times; native hosts finish it, LLP 1097 D10). In a test,
  let saves land (`clock data`, or wait for the saved state) before `reload`,
  `relaunch` or closing. In the app, show a saving state until the write
  resolves. (Authoring bench, LLP 1087, t5-pomodoro on the Android round,
  2026-10-08.)

- **A test fixture that patches `window.fetch` after boot changes nothing.** A
  data source's `fetch` is captured when the data module loads, so a stub
  installed later (a browser script's `page.evaluate`, a console patch) never
  sees its requests. Fix: to test a failure, `fail fetch "<url prefix>"` (the
  guide's testing section). For a response, lead the authored test with
  `answer fetch "<url prefix>" with 200 {"text":"Hello"}`. The driver installs
  it before the first resource load. (Authoring bench, LLP 1087, t8-library,
  codex, 2026-10-08; response fixtures, #699.)

- **`xcrun simctl io booted screenshot` can capture the wrong simulator.** With
  several simulators booted, `booted` names any one of them, not the one the
  app runs on. Fix: use the UDID the build prints (`… on iPhone 17 <UDID>`), or
  the agent's own `screenshot`, which targets the app's simulator. (Authoring
  bench, LLP 1087, t9-profile, 2026-10-07.)

- **`axe tap` misses on an Exact app about one time in three.** Its default
  style (FBSimulator `tapAt`) sometimes lands as nothing: a mute button toggled
  1 of 3, a drawer button did not open, and the app looked frozen until
  relaunched. Fix: `axe tap … --tap-style physical` (a real touch down and up),
  which hit 6 of 6; or drive by `testId` with the agent. (Bluesky clone, b12,
  2026-10-08.)

- **Records an agent drive writes are dated 2026-01-01.** The driver's clock
  starts at a fixed epoch, so `wallTime.epochAtZero + performanceNow()` is that date, and a
  `createdAt` taken from it is too: Bluesky's AppView then sorted the clone's
  test posts out of the author feed, and they turned up only through search.
  Fix: `--epoch now` (the machine's clock, read once at launch; a test file's
  `epoch now`) on any drive or test that talks to a real service, `snapback4 dev`
  included: a backend on real time otherwise sees the app's dates months early
  ("Due in 403783 min"). (Bluesky clone, b12, 2026-10-07; app farm round 2.)

- **A screenshot right after a state change shows a transition's start.** A
  `transition` (a background colour, an opacity) is held by the driver's clock,
  so the frame and the computed style still read the old value: the toggle
  looks unchanged. Fix: `clock settle` (or `clock +N` past the transition)
  before `screenshot`. (Authoring bench, LLP 1087, t5-pomodoro, 2026-10-07:
  about 5 minutes and a probe script to find.)

- **A macOS viewport screenshot omits a box's 3D rotation.** Both a static
  `rotate="-45deg x"` and a sampled axis keyframe can look unrotated in the
  default capture. Use `screenshot out.png window` to read the composited
  window; `layout` also reports the transformed bounds. (#609, 2026-11-14.)

- **Use `screenshot out.png window` to check how an `iframe` appears on macOS.**
  The default viewport capture paints a fresh guest snapshot into the frame's
  box. It can show page content while the window is still blank, or miss a
  hatch's magnification or added layers. The window capture shows what the
  window server composited. (#1282.)

- **A macOS `screenshot` shows no focus ring on a native field or button.** AppKit
  draws its focus ring only in the key window of the active app, and the driver's
  window is never key; nor is the ring in any picture a process can make of its own
  window (`cacheDisplay`, the layer tree). A focused native field looks unfocused
  in the picture, and a bare field shows only the ring Exact itself draws. Fix: do
  not judge a Mac focus ring from the driver's picture; read `state`'s `focus`, and
  look at a key window by hand. (LLP 1115.000 D7.9, 2026-10-12: an earlier lane
  concluded from the picture that AppKit's ring never drew.)

- **A test passes on the web and fails on iOS right after an input that saves.** An
  `expect` straight after `type` or `tap` reads what the input's mutation answered,
  but an input step only finishes the `then`s of answers already settled; it does not
  wait for outstanding storage ([authored tests](contract-grammar.md#authored-tests)).
  A fast web reply (the web input waits two frames) can make the `expect` pass while
  the native reply is still pending. Fix: put `clock data` after the input, before the
  `expect` that reads what its reply sets.
  (Authoring bench, LLP 1087, ios23 t5-pomodoro, 2026-10-05; iOS round 6.)

- **An `iframe` can show an app-owned document.** Use
  `src="app:/data/doc.pdf"` (also `app:/cache` and `app:/tmp`). The host
  reads it as its file type and keeps the authored sandbox; a missing or
  refused app file fires `error`, without a successful `load`. This does
  not provide a portable fit-to-width PDF viewer or toolbar controls. On Android an
  `iframe` loads `http`, `https`, `data`, `about` and `blob` URLs as given, and a
  `//` source as `https:`. A source with no scheme is a file the app ships (leading
  slashes dropped). Any other source, `app:/` included, and a path that names no
  shipped file or leads outside them, shows an error page, and the host logs why.

- **On Windows an `iframe` is a window above the app.** WebView2 draws the guest
  in a child window at the frame's box, so a popover, a sheet or anything else
  painted over that box is hidden behind the guest. Keep painted content clear of
  a frame's box, or hide the frame (`display: none`) while something covers it.
  A Windows frame shows `http`, `https`, `data`, `about` and `blob` URLs and pages
  under `assets/` and `deck/`; an `app:/` file, or a URL on `exact.invalid` (where
  Windows serves its frames), fires the frame's `error`, and a `partition` its
  `navigateerror`. Without the WebView2 runtime a frame draws nothing, and its
  `error` says why.

- **On Linux an `iframe` needs the system's WPE WebKit 2.54 or later.** Debian
  testing (forky) and unstable (sid) package it (`libwpewebkit-2.0-1`); Debian 13
  (trixie) has 2.48, and Ubuntu and Fedora do not package it yet. There the
  frame keeps its box, draws nothing, `tree` calls it `unavailable`, and the
  journal says why once. WebKit's sandbox (bubblewrap) must be allowed to make
  namespaces: in a container with Docker's default confinement the frame is
  unavailable, and the journal says so. Wherever a frame is unavailable, on
  Windows too, its `error` fires with the journal's reason where `load` would
  have: once when it mounts and again for each new `src`, whether or not it is
  displayed. Handle `error=` to show a fallback instead of waiting for a `load`
  that will not come. The guest loads on real time: drive it
  with `clock +N real`, not `clock settle`. The agent's `tap` and `type` act on the
  app, never on the guest; only the person's own pointer and keys reach it, and
  a press in a frame gives it the keyboard (Tab leaves a frame but does not
  enter one). The
  sources and refusals are Windows' (`app:/` and `exact.invalid` fire `error`, a
  `partition` its `navigateerror`), and an app's pages are served at
  `exact-app://app`, as on Apple.

- **`EXACT_MAC_BIN` overrides the bundled macOS launch and skips the freshness
  check.** A bare executable named by this override has no bundled App Transport
  Security policy. An executable inside an `.app` reads its assets (bundled pages,
  images, fonts) from that bundle's `Contents/Resources`; a bare one reads the
  build capture under this shell's target directory, and the driver refuses when
  that capture is missing. `EXACT_ASSETS` names another root.

- **A bundled web page that works on the web can break on Apple if it reaches its
  parent, sets cookies or registers a service worker.** An `iframe` of an HTML page
  under `assets/` or `deck/` (a built web app: scripts, styles, fonts, chunks,
  workers, wasm) loads with its files on the web, macOS and iOS. On the web it is same-origin
  with the app's page; on Apple it is `exact-app://app/<path>`, a secure context
  with no app page above it, where WebKit refuses `navigator.serviceWorker.register`
  and drops `document.cookie`. Fix: talk to the app by `postMessage` only, keep
  saved data in `localStorage`, IndexedDB or OPFS (kept across launches on all
  three), and treat a service worker as optional. Untrusted content belongs at its
  own URL, or under a `sandbox` without `allow-same-origin`. (LLP 1020.001 D5;
  Exact Draw, 2026-10-15.)

- **A bundled page cannot fetch an `app:/` path.** A page under `assets/` handed
  `app:/tmp/a.pdf` in a message cannot load it: no browser fetches the `app:`
  scheme, and `readFile`'s bytes posted to the page stop at 16 MiB. Fix: name the
  file in the page's own `src`, encoded,
  `` src=`assets/viewer/index.html?file=${encodeURIComponent(path)}` `` (unencoded,
  `report #2.pdf` or `a&b.pdf` is cut short), and read
  `new URLSearchParams(location.search).get('file')` as a URL: each `app:/cache` or
  `app:/tmp` value there becomes one the page can fetch, until the frame's `src`
  changes. `app:/data`, a link or a file that is not there is emptied, and the host
  logs `… is not given (…)`: copy the file into `app:/cache` first. An HTML, SVG or
  XML file comes as `application/octet-stream`: read its bytes to show it. Android
  gives no files: its page sees the paths. (LLP 1020.001 D7, 2026-10-29.)

- **A magnified Mac iframe still lays out at its box's width.** For a sharp canvas
  preview with the original line breaks, load your own wrapper with a fixed-size
  HTML iframe and set `apple.magnification` on the outer Exact frame. The child
  must allow framing. [Sizing and wrapper example](reference.md#enlarge-an-iframe-on-macos)

- **A browser tab's title comes after its load.** On Apple a partitioned
  `iframe`'s `navigatesuccess` usually carries the old or an empty `title`: WebKit
  reports the new one a moment later, as its own `currententrychange`. Show the last
  record's fields, not the ones `navigatesuccess` had. The commands (`navigate`,
  `traverseHistory`, `reload(id)`, `stopLoading`) move only a frame with
  `partition=` on Apple; without one they fire `navigateerror` with
  `NotSupportedError`. On Android they move a frame in a `persist:` partition where
  `exactPage().iframePartition` is true; `reload(id, ignoreCache=true)` answers
  `NotSupportedError` there. `clearSiteData` from Rust data code answers
  `NotSupportedError` unless `@exact/browser` is in the plan (via `app.json`'s
  `rust.data.packages`, a Contract `use`, or an `app.ts` import): a module call
  is admitted only by a row of the plan (LLP 1133.002 D14).
  (LLP 1020.002, stage 1, 2026-10-23.)

- **A frame without `newwindow=` opens nothing.** On Apple a guest's
  `target=_blank`, ⌘-click and `window.open` reach the app only through
  `newwindow=`; without it they are refused, and an OAuth sign-in that opens a
  popup waits forever. A tab disposition opens nothing even with it: the action
  opens the tab. Under the agent, a guest `tap` whose click opens `alert`,
  `confirm` or `prompt` answers at once with `held=<ticket>`; the page waits until
  `tap @<ticket> ok` (or `cancel`, or `type @<ticket> <text>` for a prompt).
  (LLP 1020.002, stage 2, 2026-10-25.)

- **Calling a native module package from Rust data code needs it in the plan.**
  TypeScript that `app.ts` reaches and that imports a package puts it in the
  plan; a Rust data crate cannot be scanned before `modules.rs` is generated, so
  list any package that only Rust data code calls in `app.json`'s
  `rust.data.packages` (for example `"packages": ["@exact/browser-automation"]`).
  Without that entry (or a `use` in Contract or import in `app.ts`), every call
  answers `NotSupportedError` and the journal says `not a module this app's
  plan names`. For `@exact/browser-automation` specifically: without
  `browser.automation` in the grants each call answers `NotAllowedError`, a
  frame without `partition=` answers `NotSupportedError`, an `evaluate` that
  opens `alert`, `confirm` or `prompt` answers only once the dialog is answered
  (so call `handleUserPrompt` after `userpromptopened=` without awaiting it
  first), `expression` is one expression (`callFunction` takes statements),
  `functionDeclaration` (in `addPreloadScript` and `callFunction`) is a string
  of source, since natively `fn.toString()` gives Hermes's `[bytecode]` stub,
  and `result` is typed as a record (`as unknown as string`).
  (LLP 1020.002, stage 4, 2026-10-25; updated for `rust.data.packages` in #2291.)

- **A local PDF in an `iframe` is no web page on Apple.** An unsandboxed,
  unpartitioned frame of an `app:/` or `assets/` PDF shows PDFKit's view: `tree`
  gives it `pdf` and `pages` and no guest outline, a guest `tap` or `type` fails, and
  the frame commands answer `NotSupportedError`. `captureScreenshot` still works,
  its `clip` in the view's points. A `sandbox` keeps WebKit's PDF view. A capture's
  answer is the frame's `capture=`: a path that is not an `app:/data`, `app:/cache`
  or `app:/tmp` file answers `SyntaxError`, and the web always `NotSupportedError`.
  (LLP 1020.002, stage 3, 2026-10-25.)

- **A local server behind an `iframe` is loaded from the frame's parent, not the
  app.** On macOS an `iframe` of an `http(s)` URL with no `sandbox` is the web view's
  own document. With a `sandbox` on macOS, and always on iOS, it is the child of a
  wrapper page at `http://exact.invalid` (for an `http:` guest) or
  `https://exact.invalid`: the page's first request is a cross-site navigation, and
  `window.parent`'s origin is the wrapper's. Either way its request carries
  `Referer: http://exact.invalid/` (or `https:`), the parent's origin, as a browser
  sends it for a cross-origin frame; Android's frame, a page of its own, is asked
  for with the same value. On the web the parent is the app's own
  page, whose loopback port differs between the dev loop and an `agent web` or
  `test web` run. A server that checks `Origin`, `Referer` or `Sec-Fetch-Site`
  against a fixed list therefore refuses its own page on some hosts. Fix: admit the
  page by a token in the `src` URL the data module builds, and keep the origin check
  for the API requests the page itself makes. (Exact Draw, 2026-10-15.)

- **An embed inside a bundled page gets no `Referer` on Apple.** An `iframe` the
  app writes is asked for with its parent's origin as `Referer`, which an embed
  that requires one (YouTube's player, else "Error 153") accepts. An `<iframe>`
  written in the HTML of a page under `assets/` is not: that page is
  `exact-app://app/<path>`, and WebKit sends no `Referer` from a custom scheme,
  whatever its `<meta name="referrer">` says. Fix: put the embed in the app's own
  `iframe`, or give the player what identifies its embedder in its URL (YouTube's
  `origin` or `widget_referrer` parameter). (#704, 2026-11-15.)

- **A focus ring never shows in an `agent macos` screenshot.** `type save key Tab`
  moves the focus (`state` reads it in `focus.logical`), yet neither `screenshot`
  nor `screenshot … window` shows AppKit's ring. Cause: the agent's app is an
  accessory whose window is ordered front but never key, and AppKit draws a focus
  ring only in the key window; nor can a script activate a dev build here (macOS
  refuses `activate` from the background). Fix: read the focus from `state`, and
  for the ring itself make the presenter's window an `NSPanel` with
  `.nonactivatingPanel` in an XCTest (it becomes key without activating the app)
  and read its pixels with `CGWindowListCreateImage`. (Issue #179, 2026-10-07.)

- **A drive script kept in the app folder makes the build stale.** A `drive.py` beside
  `app.contract` made the driver refuse the next drive until `bun exact.mjs web-build`.
  Cause: a file in the app folder counts as a build input unless no build reads it: an
  output (a screenshot, a log), a `.sh` or `.ops` helper, anything under `tools/`,
  `shots/` or `repros/`, a file git ignores outside the input trees (`data/`, `web/`,
  `assets/` and the like count even when ignored), and a script or `.json` that `app.ts`
  never imports (with no `app.ts`, every one counts). Fix: keep drive scripts, evidence,
  logs and runtime files in the app's `.exact/` (no build, dev-loop watcher or freshness
  check reads a dot directory at the app's root), in `tools/`, or outside the app folder.
  (Authoring bench, LLP 1087: five builders, 2026-10-05; Depot's evidence JSON,
  2026-10-05.)

- **A latency test passes at once, or a reply never lands.** Cause: every drive
  holds the app's clock, in every browser and on every host: `clock +N` moves the
  app's time and nothing else, while a `fetch`, a storage call or a stream's next
  message arrives on real time. Fix: `clock settle` to land what is in flight;
  `clock +N real` to let N ms of wall time pass with the clock moving alongside
  (polling, a server push, a measured latency). `state` lists what is pending.
  (Depot on three backends, 2026-10-05.)

- **A date input reads `10/05/2026` beside a label the app wrote in UTC.** Cause:
  `input type="date"`/`"time"` show the browser's own locale format and mean a
  local wall time, as on the web; the app's label used another zone. Fix: label in
  the viewer's zone, or pass `--locale` and `--time-zone` on a drive (`locale` and
  `time-zone` lines in a test file) so both agree and the run stays reproducible.
  (Depot, 2026-10-05.)

- **The same test passes on the web and fails on iOS at a date past `max`.** Cause:
  the runner refuses a date, time or datetime outside `min`/`max` (the agent says the
  date was refused) on iOS, macOS, Linux and the wasm web; the JS web target keeps the
  value as a browser's date input does. Fix: test values inside the range, or the
  bound itself. (Authoring bench, t7-wizard on iOS,
  2026-10-05.)

- **The agent taps the simulator by screen coordinates** (`axe tap -x -y`,
  `simctl`), and the drive breaks whenever layout moves. Cause: the controls have
  no `testId`, or the driver was not used on iOS. Fix: give every control a
  `testId` and drive with `bun exact.mjs agent ios tree "tap <testId>"
  "screenshot s.png"`; find targets with `tree`, or `tree --ax` for the
  accessibility tree. (Exact-new iOS app feedback, 2026-10-04.)

- **An iOS build replaced the app another session was driving.** Simulator
  builds use `--sim` or `EXACT_SIM`; `--phone` names a physical device.
  Without an explicit simulator, selection can reuse one with the app
  installed. Git worktrees share an app's bundle ID, so this can select
  another worktree's simulator. Create a simulator for each concurrent
  worktree with `xcrun simctl create "<name>" <device-type> <runtime>` and
  set `EXACT_SIM=<udid>` for its builds, tests, verification and agent runs.
  Pass `--sim <udid>` when invoking `build.mjs` directly.

- **`tap <row>` pressed a link card, Like or Repost inside the row.** Cause: a
  plain tap aimed at the row's middle, and a finger there presses the deepest
  control (the Bluesky clone liked and reposted real people's posts,
  2026-10-09). Now a tap that names a node presses that node: one with its own
  `press` is pressed beside the control its middle holds (the reply's `avoided`
  says so, `at` where it landed), or refused when no point of it reaches it; one
  without a `press` refuses rather than press a control inside it
  (`tap post-0 would press card-0 inside it; tap card-0, or tap post-0 at <x> <y>`).
  Fix: tap the control by its own `testId`, or `tap <row> at <x> <y>` (a point
  from its top left) for whatever a finger there reaches; name a point too when a
  refusal says no point reaches the row but a thin strip of it does (the search
  is a grid). Every host (LLP 1012 §1).

- **Every date in a screenshot is 1 January 2026** (31 December 2025 west of UTC).
  Cause: the agent's clock starts at `2026-01-01T00:00:00Z`, in UTC. Fix: `--epoch <ISO time> --time-zone <zone>` on
  `scripts/agent.mjs` for dates that read as intended and stay reproducible; in a test
  file, `epoch "…"` and `time-zone "…"` lines, so a run without the flags still means it.
  Against a live backend, `--epoch now` (`epoch now`) instead.
- **Every app launches slowly on the same iOS simulator.** An XCTest UI session can leave accessibility enabled
  across reboots. `test ios` reports the existing settings and the commands to
  clear them. [Timing an installed build](recipes/porting-and-release.md).
- **A simulator measurement shows a 100–200 ms stall the app never makes.** A
  plain launch's frames hold 16.7 ms, but a run driven with `axe` shows one
  stall with no batch applied about 0.4 s after `axe` first reads the screen
  (`describe-ui`, `swipe`, `tap` by label), and every push afterwards is 30+ ms
  slower. Cause: an accessibility client turns on UIKit's accessibility runtime
  in the app; Time Profiler puts the whole stall in
  `-[UIApplication _accessibilityInit]` (loading the accessibility bundles,
  starting the server), and from then on UIKit keeps accessibility state for
  every view it moves. A phone pays this only with an assistive technology on
  (VoiceOver, Voice Control, Switch Control). `xctrace` and `sample` attached to
  the app stall it too, and so does an `agent ios --touch platform` drive, which turns
  the simulator's accessibility on while it runs and puts it back at its end (euxy's
  launch: 1.4 s more). Fix: time a plain launch; drive taps with `axe touch`
  (HID, no accessibility) or have the host press a row itself, and read frames
  from Save Trace or a temporary log, not from a run an accessibility client
  touched. (x2-perf, 2026-10-05.)
- **A `sample` of an agent-driven Mac app blames the presenter for a scroll.** Twenty
  wheels in Excord put most of the main thread in `ExactSession.apply` →
  `Presenter.apply`, about 0.75 ms a batch, over 1,800 batches that carried no ops.
  Cause: the agent applies a batch for each of its own clock steps (`Agent.clockStep`)
  and position reports (`tellAgentOffset`): 1,533 of the 1,573 empty batches in that
  drive, against 13 from the app itself. A real session makes none of them. Fix:
  measure scrolling from a recording of a real session (Record Frames in the developer
  menu, on before it scrolls and off after, which saves its trace; on tvOS, ⌘D on a
  keyboard opens the menu); in an agent drive's
  profile, discount every stack under `Agent`. (Excord, the Mac transcript, 2026-10-27.)
- **`axe` stops delivering taps.** Use `axe` only as a last resort, for native
  chrome only a normal launch presents (bars, `UIMenu`s); drive everything else
  with `agent ios` by `testId`. After `axe touch --down --up --delay` (a long
  press) or an `axe drag`, a following `axe tap` often reaches no window; it is
  intermittent, and a native bar button can miss the same way with no gesture
  before it. `axe touch --down --up` lands more often, not always. Fix: use the
  agent's own taps where it can; with `axe`, tap by touch, check every step with
  `axe describe-ui` before the next, and `xcrun simctl shutdown` / `boot` the
  simulator when taps stop landing. `axe` also cannot press tab bar items or
  `UIMenu` rows. (Signal Clone, builds 10 and 11; reproduced on `05d0c576e`.)
- **A `UISwitch` does not flip under `axe tap -x -y`.** Cause: a tap by
  coordinates resolves no element, so `--tap-style automatic` sends the
  simulator's own tap, a touch with no duration, and iOS 27's `UISwitch`
  ignores it: a bare UIKit app's switch does not flip either. A grouped
  list's toggle (LLP 1084) looks broken while its app logic is fine. Fix:
  `axe tap --id <testId>` (a switch element gets a physical touch),
  `axe tap -x <x> -y <y> --tap-style physical`, or
  `axe touch -x <x> -y <y> --down --up`; or the agent's `tap <testId>`.
  (Signal Clone Privacy, 2026-10-04.)

- **The software keyboard does not rise after `axe type`.** A field takes
  focus (its caret blinks) but no keyboard rises, and `keyboardWillShow`
  never fires, so nothing that rides the keyboard can be measured. Cause:
  `axe type` sends HID key events, and after them the simulator shows no
  software keyboard until its hardware keyboard is turned off. A reboot
  does not always clear it. Fix: turn the hardware keyboard off with
  CoreSimulator's private
  `-[SimDevice setHardwareKeyboardEnabled:keyboardType:error:]` (`NO`,
  type `0`); the keyboard rises for the focused field, which keeps its
  text. A short Objective-C tool reaches the device: `dlopen`
  `/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator`,
  call `+[SimServiceContext sharedServiceContextForDeveloperDir:error:]`
  with the Xcode's `Contents/Developer` and then
  `-defaultDeviceSetWithError:`, and take the entry of `-devices` whose
  `-UDID` matches. Call it again after each `axe type`, or type by tapping
  the keyboard's keys with `axe tap`, which leaves the keyboard up. A
  Device Hub window gives the same symptom another way: it writes the
  device's `com.apple.keyboard.preferences`
  `AutomaticMinimizationEnabled = 1`, which keeps the software keyboard
  minimized until the key is deleted (LLP 1078, "As built (app half)";
  `scripts/smoke-duo.mjs`). Setting that key to false does not undo
  `axe type`. (Signal Clone keyboard timing, 2026-10-05; Lexy sign-in,
  2026-11-09.)

- **A storage test fails with `storage is busy`, or storage is "unavailable in
  agent mode".** Cause: a drive has no storage unless it names a scratch store, and
  an open SQLite database locks its file until close. Competing opens now wait
  up to 10 seconds; a timeout means another handle or tab still owns it.
  Fix: `--storage <name>` on an `agent` drive (authored tests get a
  store of their own), and close each handle in `finally` or reuse it through
  `Snapback.switcher`. Queue short-lived `storage.sqlite.open` calls in `app.ts`
  ([the human guide](contract-for-humans.md#writing-the-data-module) shows one).
  (LLP 1086 reading-list example, 2026-10-04.)

- **A browser proof reopens an old password session after rebuilding the backend.**
  `agent web --storage <name>` now resets its scratch profile on each CLI run.
  `--keep-storage` deliberately preserves it; `--reset-storage` explicitly
  starts empty. Use `fresh` only with `snapback4 dev`; against `serve`, provision
  uniquely keyed fixtures or log in to a provisioned account. Backend rows
  survive browser resets. `E_AUTH` from the server forgets the current managed
  session. (Wave 9, lanes 015/060, 2026-10-12.)

- **An agent drive shows the app's defaults (a mock, an empty store) though
  the app's files are there.** Cause: a web drive without `--storage <name>`
  (a native one uses the store `default`, kept between drives), or an authored
  test, whose store starts empty: the data
  module reads an empty store (`readFile`, `readdir`, `stat` and `realpath` reject
  with code `ENOENT`, as for a missing file) and every write throws "storage is
  unavailable in agent mode…", so a module that catches a missing file falls back
  silently, as it would on a fresh install (the drive says so once, after the first op that
  met a refusal, a screenshot too: `note: this drive names no --storage, so the
  app's storage was refused …`).
  The installed app's own files are not the drive's: a named scratch store lives
  apart (on iOS under `Library/Caches/exact/<app id>/agent/<name>/data`). Fix:
  `--storage <name>`, and copy the files the drive needs (a config, a saved
  store) into that folder first; `logs` shows the module's `console.log`.
  (Signal clone, live transport, 2026-10-05.)

- **A drive shows another app's data.** Cause: a store is named by the app's id, and
  apps made before `exact new` wrote a unique id share one when they share a name
  (`com.example.contacts-exact2`, a bake-off's every round): a native drive's
  `--storage s1`, a simulator's container and the installed app are that id's. A
  development web build names its browser storage by the app's resolved id too
  (`app.id` with any selected variant's `idSuffix`), kept apart from a release build
  on the same origin; two checkouts of one app share browser storage, while a web
  drive's `--storage <name>` still isolates Chrome's profile and port by directory as
  well as id. Existing browser data written under the older directory-keyed
  development names is left behind and not migrated. Fix: give an older app an id of
  its own, in `app.json`'s `app.id` (and `id`), as `exact new` writes them
  (`com.example.<name>-3f9a2c`), and in an `appId` its `app.ts` exports.
  (LLP 1116.004 D8, bake-off round 6 contacts.)

- **A key kept with `store.keepKey` is gone after a reload on the WebKit carrier.**
  Cause: Playwright's WebKit stores no `CryptoKey` (IndexedDB's `put` throws
  `DataCloneError`; Safari and Chrome store one), so the web host holds the pair
  in memory and `logs` says `store.keepKey: not kept: …` once. After a reload
  `store.key(name)` answers `null`. Fix: drive a kept key across a reload on
  Chrome, and have the app treat a `null` key as signed out.
  (LLP 1069.005 D1b.)

- **A save that fails in the background is lost to the person.** An answer that
  saves unawaited has replied before the write fails, so no answer reports it;
  `logs` has `storage failed: …`, but the person sees nothing. Fix: keep the
  error in the module (`.catch((e) => { saveError = e.message; })`) and say it
  in the next answer. (LLP 1097, x2apps drums.)

- **A read misses a save chained on a promise.** `saving = saving.then(() =>
  storage.fs.atomicWriteFile(…))` issues the write only when the one before it
  lands, so a read issued meanwhile runs first and sees the older file. Cause:
  the module's storage runs in the order it was issued. Fix: call storage in
  the answer (`storage.fs.atomicWriteFile(…).catch(note)`) and let the queue
  order it. (LLP 1097 §1.)

- **Two awaited writes of one answer had another's write between them.**
  Answers interleave at their awaits, as two async calls do on the web. Fix: put
  writes that must stay together in one `transaction` (SQLite) or one operation.
  (LLP 1097 D4.)

- **A database stays locked after the answer that opened it failed.** An
  answer that opens a database and fails, or that the runner let go, leaves its
  chain running in the background; if that chain throws before `db.close()`,
  the handle stays open and every later open finds the database busy. The host
  does not close it for you, since an app may keep or share a handle across
  answers. `logs` says `storage: app:/data/x.db is still open after a failure in
  background work that opened it`. Fix: close in a finally,
  `try { … } finally { await db.close(); }`. (LLP 1097 D7, Charlie,
  2026-10-07.)

- **Native button contents can be viewless.** Read color ownership from
  the face's `rows.title`, `rows.subtitle` and `rows.symbol` `written` fields.
  Walking child views misses these contents and can replace a child's authored
  color with an inherited active color.

- **A native button refuses an image's frame or a third text.** Its face is
  semantic: two texts (title and subtitle) and one symbol image. Raster faces
  need `appearance="none"` until every graphical host paints them. The symbol's size
  is `font-size` on the image, not `width`, `height` or `object-fit`. Its own
  colour is `-exact-tint-color`; the title's is `color`. Use a custom `button`
  without `appearance="auto"` for aligned image frames or arbitrary children.
  `-exact-corner-style` is admitted only on a native button, including through
  classes. `-exact-control-size` is admitted on a native button, a native
  `select` or single-line `input` (directly or in a `control` part alongside
  `accent-color`; refused on `input type="file"` by Apple hosts, on
  `input type="color"` by native hosts, and on terminal and watchOS), and a
  segmented control
  (`tablist` or `radiogroup`); `textarea` and `appearance="none"` controls
  refuse it. On iOS, `select` maps to `UIButton.Configuration.buttonSize` while
  `UITextField` keeps Dynamic Type `.body` as a declared platform stand-in.
  (LLP 1069.011.001 D8, D12–D14; LLP 1104 D3; LLP 1139 D2/D6.)

- **`Request::continuation` does not compile: "type annotations needed"**, or
  an Apple production build answers a source's request with `Unlinked("io")`.
  A continuation runs on the host's executor, which an Apple production build
  links only with `io` (LLP 1047.001 D12). Declare the work on the source that
  builds it: `impl exact_runner::HostWork for MySource {}`, and write
  `Request::continuation::<Self>(token)`. The build script passes
  `exact_bake::hands_out_work!(source)` to `compatibility_id` beside the grants,
  so the bake links `io` with nothing in `app.json`; pass the source the entry
  runs, which may not be the one the bake runs (Markdown Stress bakes with
  `MarkdownStress` and runs `NativeMarkdownStress`). A source that forwards
  another's continuations declares it too. A TypeScript module needs nothing:
  its bake reads the bundle for the prelude's timers (`setTimeout`,
  `AbortSignal.timeout`) and `scheduler.yield()`, and links I/O for a native
  slot's `native.later()`. It cannot see a timer the
  module names at run time (`globalThis["set" + "Timeout"]`), nor a source
  that names another type's marker: those are refused by name. A push of a
  module that newly hands out host work to a binary without `io` is refused
  (`appleUses.io`): bake a new binary.

- **Natively, a Snapback resource or mutation fails with `native call outside an
  answer` while the same app works on the web.** Seen with five resources
  opening one `Snapback.switcher` partition at launch, and with a `setTyping`
  write overlapping a `sendMessage` write. Cause: the native device is the
  data module's native module, and the executor attributes a continuation to
  the answer whose fetch resumed it; a source that awaited another answer's
  promise (the switcher's opening, the partition's round in flight) continues
  after that answer ends, and its next device call is refused. On the web the
  device is wasm in the page, with no such guard. Fix: one read resource
  answering everything the view shows (a `snapshot`), and writes that
  `db.write` (admit; the device predicts) rather than `db.send`, so no write
  waits on a round: the write's `refreshes world` runs it. Gate the live
  timer on `not pending(...)` of every mutation. (Harmony, `~/projects/harmony`,
  2026-10-21.)

- **The Mac or iOS app says `Snapback4: the native module is not available: …
  link exact_snapback4::Module`.** `exact new --snapback` wires the web's wasm
  device only. Fix: in `apple/src/lib.rs` and `linux/src/main.rs`, wrap
  `exact_snapback4::Module::new(APP, GRANTS)` in a struct implementing
  `exact_js::NativeModule` (`configure_storage`, `call`), attach it with
  `.with_native(factory)` on the `exact_js::Module`, add `exact-snapback4` and
  `serde_json` to those crates' `Cargo.toml`, then `bun exact.mjs lock`.
  (Harmony, 2026-10-21.)

- **The web build refuses every brand token (`color="ink.light"` is not a valid
  `color`) that `contract build` accepted a moment ago.** Cause: a later line
  in `app.forma` was refused (here `color-mix(in oklab, AccentColor 16%,
  transparent)`, `forma-residual`), and the web build reports the tokens the
  design would have defined, not the design's refusal. Run `bun exact.mjs
  contract build app.contract --json`, which names the design's line. Also:
  a token's name is identifiers joined by dots (`hue.rose`, never `hue.1`).
  (Harmony, 2026-10-21.)

- **A brand token named by data (a custom emoji's `fill` from the server) is
  black on iOS and the Mac, right on the web.** Natively a token is resolved
  where the compiler sees its literal; a string from a source is not one.
  Fix: a `fn fillToken(name: string): string` whose arms return the literal
  token names, and for an SVG path `fill="currentcolor"` with the token on an
  ancestor box's `color` (a token on `fill` itself draws black on the web).
  (Harmony, 2026-10-21.)

- **`bun exact.mjs forma check .` in an app outside the checkout says each icon's
  SVG under `assets/` is missing though it is there.** The check resolves
  `assets/<path>` from the process's working directory, which `exact.mjs`
  moves to the checkout; the app's build finds the files. Trust
  `contract build`, or run the check from the checkout naming the app's
  absolute path. (Harmony, 2026-10-21.)

- **Under `agent macos` the tab bar sits at the bottom and no list splits beside
  its detail.** The agent shows authored chrome by default; pass `--chrome
  platform` to see the sidebar and the split as a person does (the screenshot
  then captures the content column only). (Harmony, 2026-10-21.)

## Websites

- **A photo that should fly between two pages stays put while the page beneath is
  mounted.** On the web as natively, a `sharedElement` name pairs only when the leaver is
  destroyed and the arriver created in one commit. A site that keeps every stack entry's
  content (`for e in t.stack`) destroys nothing on a push. Keep each route's `navigationKey`
  column mounted (the host's Back needs the route beneath) and put its content under
  `if inApp or e.id == top(nav).id`: in a browser the card leaves as the product arrives, and
  `shared.js` runs a view transition. A Back or Forward flies too, unless the browser
  animated it itself (`hasUAVisualTransition`: a phone browser's swipe back can).

- **A parameterized page is absent from a static build unless its route lists its
  pages.** Declare it with `render=build pages=productPages()`. The source returns
  `string[]`: the values of the route's one parameter. Both renderers ask it once in the
  render environment and render each returned value, encoding it as a path segment. An
  app `exact new` made needs no Rust render entry. A source that fails or misses its
  deadline fails the build; an empty list renders no pages. A static build contains only
  the returned values. A listed value whose location a route declared earlier also matches
  fails the build, naming both routes: with `special "/product/special"` before `product
  "/product/:id"`, the page at a listed `special` is `special`'s.

- **A link to the same route with a new query pushes a second entry.** A filter written as
  `link href=(path("shop") + "?cat=" + c)` on the shop page reached `follow`, whose
  `go(nav, url)` pushed `/?cat=dry` as a second `shop` entry, so a derive reading
  `first(stack(nav).filter(e => e.name == "shop"))` kept the first entry's empty query and
  the filter did nothing. `agent web … state` shows the stack. Read the last entry
  (`.at(-1)`), or `replace` when the top is that route and the URL is its own:
  `nav = top(nav).name == "shop" and (url == "/" or url.slice(0, 2) == "/?") ? replace(nav, url) : go(nav, url)`,
  so Back leaves the shop rather than stepping through each filter. (The same store, 2026-11-01.)

- **A route that says `activate=interaction` offers a browser's agent no tools at load.** Its page
  registers its faced tools with `document.modelContext` only when its script starts: at the
  person's first use of a control or of a key chord that a rendered `button` names in
  `aria-keyshortcuts` (the page then presses that button once), on a page with an `intersect`
  handler at a scroll or when that element shows, or when the viewport differs from one the page's comparisons were rendered for.
  Until then `getTools()` is empty. Leave `activate` unsaid on such a route: in an app with a faced
  tool on the web door, an undeclared route whose page would wait for the reader activates `idle`
  instead, and registers its tools once the page has loaded and is idle. (Exact Bistro, a WebMCP
  demo site, 2026-11-12.) From Chrome 160 an agent may read a page's tools before `load`. An
  `idle` page asks it, from its head, to wait until its tools register (at most 10 s, with
  `document.modelContext.waitForToolsUntil`); an `interaction` page asks nothing, so an agent that
  reads early finds no tools. (Exact Docs, 2026-12-10.)

- **A Rust `else source()` row that cannot answer deterministically at build fails the web build.** The
  page loads a Rust module after its first frame, so the web build asks a fresh module session for `/`,
  each static client route, any client-rendered `notfound` route, and each supported locale table, keeping
  pure launch answers for each baked route's first frame while leaving `out/app.plan` and the JS server
  bundle unbaked for `render=build` and `render=request` (running all fallbacks live when any `else` row
  writes the store or depends on device inputs, and deferring boot if a browser-evaluated argument misses
  the baked table; beside `app.ts`, Rust-owned `else` rows validate through both providers and run live
  once the module loads). A Rust `else` source that answers `Answer::Later`, fails, reads the ambient clock,
  or draws randomness (directly, through module state, through a tainted argument, or by reading a tainted
  `secret.keep` key) on any route or locale fails the build by name. Answer it with `Answer::Now` from
  compiled data, or write `else empty(…)`. (expo/exact#3608, 2026-12-06.)

## Working on Exact itself

- **SwiftPM imports need more than Swift module paths.** An App Intents
  typecheck with only `-I` and `-F` loses C and Objective-C module maps and
  headers. Preserve the shared dependency target's compiler import flags when
  compiling consumers and gathering their constants. A roster probe also needs
  its own executable beside the package's resource bundles: `Bundle.main` in
  Bun refers to Bun's bundle.

- **An Android regression test still runs the temporarily reverted code after
  the source is restored.** A revert and restore close together can leave
  Gradle reporting `compileDebugKotlin UP-TO-DATE` and reusing the class from
  the reverted source. Run the restored test with `--rerun-tasks`; an ordinary
  second test run does not prove the restored source was compiled. (OAuth
  logout regression audit, 2026-11-14.)

- **A CDP adapter re-sends known children and Styles stays empty.**
  `DOM.setChildNodes` replaces the frontend's node objects. Repeating it for
  children already introduced can leave the selected object different from
  the DOM model's current object of the same id; the matched-style result is
  then discarded. Introduce children once per document, and invalidate ids on
  `DOM.documentUpdated`. Source-linked styles also need property ranges inside
  their style range, or the frontend hides their declarations. Verified with
  stock Chrome 156.0.8078.74 in LLP 1155's stub gate (2026-10-30).

- **The Mac agent carrier is not exported by `agent-launch.mjs`.**
  Use `open` from `agent.mjs`, or its underlying `openStdio` from
  `agent-stdio.mjs`; the session's `op` sends a wire request. `agent-launch.mjs`
  contains shared helpers and the browser's `Cdp` client, not `launch`/`send`
  exports. LLP 1155's implementation brief named the wrong module.

- **Bundling `host/web-js/rt.js` alone reports missing imports.** Its
  `./navigation.js` and other relative imports are supplied beside it by the
  web build, so `bun build host/web-js/rt.js` is not a valid host build. Use
  `host/web-js/build.mjs` to verify the target, or `bun build
  host/web-js/rt.js --external '*'` for a syntax-only check. (Events lane,
  2026-10-11.)

- **A bisect that shares another worktree's Cargo target directory builds
  stale code.** `CARGO_TARGET_DIR` pointed at one worktree while checking out
  older commits in another left generated enums (`PropId`, `Stdlib`) from the
  wrong commit, and the build failed for no reason in either tree until a
  full `cargo clean` (65 GiB). Give a bisect or a second worktree its own
  target directory. (2026-10-06.)

- **A platform feature looks missing, and you start building it.** Cause: the
  feature already exists under a name you did not search for. Haptics
  (`haptic()`, `-exact-press-haptic`) were proposed as a new gap after they had
  landed. Fix: before calling something missing, search
  `docs/contract-for-agents.md` and `docs/reference.md`, and ask `contract vocab
  <name>`. (Signal Clone, 2026-10-04.)

- **`build.mjs --test --ios` never returns after the tests pass.** Cause:
  `xcodebuild test` can sit for ten minutes or more after `Test Suite 'Selected
  tests' passed` and its `Executed N tests` line, with or without your change
  (seen on 2026-10-05 on an iPhone 17 Pro simulator, Xcode 27). Fix: run it in
  the background with its log in a file, wait for the `Executed N tests …
  seconds` line of the whole run, read the verdict from it, then kill the
  `xcodebuild test` PID whose `-derivedDataPath` is under your own checkout.
  `build.mjs` then reports `BUILD INTERRUPTED`, which is not a test failure.
- **A manual iOS XCTest relink crashes with `no __TEXT,__exact_compat`.**
  A normal app build left an archive that reads its compatibility document
  from a Mach-O section; Xcode's test bundle supplies none. Before
  `xcodebuild build-for-testing`, rebuild the embedded test archive with the
  Cargo step in `host/apple/build.mjs`'s `test` function, without
  `EXACT_BAKED` or a linked bake. Then relink and run the focused class.
  (QUEUE 638 review, 2026-10-23.)

- **A manual hosted XCTest rerun uses an older build.** The hosted
  `.xctestrun` loads the test bundle copied into `ExactTestHost.app/PlugIns`,
  not the bundle an incremental Xcode build updates. Refresh it with
  `hostedIn` from `host/apple/xctest.mjs` and re-sign the host before rerunning,
  or use `build.mjs --test --ios`, which refreshes the copy.

- **`build.mjs <app> --test` can break tests that assume Caltrain data.** The
  Swift suite links the named app's plan and sources; its owner and batch tests
  call `defaultLocation`. Use `build.mjs --test` for the full AppKit suite, then
  drive a fixture app separately with `agent macos --app <app> --plan <plan>`.
- **A web wasm `--plan` override cannot add an unlinked capability.** The wasm
  artifact links capabilities from the app's baked `app.contract`. A separate
  plan that first uses geometry can boot with `Unlinked("geometry")` even when
  that plan works on the JS and native hosts. Bake the test Contract as the
  app's source when testing a new wasm capability.
- **Conformance fails on apps you didn't touch.** Cause: `host/web-js/conform.mjs`
  compares against wasm dists under `--wasm-root` (default `/tmp/e3-wasm`, shared by
  every checkout), and without `--build` it uses whatever another checkout or an
  older commit left there. Fix: name the apps and pass `--build` with a
  `--wasm-root` of your own (`conform.mjs <app> --build --strict --wasm-root
  /tmp/<yours>`). With no apps named, an empty root compares nothing and passes.
- **Conformance stops at once with `ERR_OSSL_X509_PUBLIC_KEY_DECODE_ERROR`.** Cause:
  `/usr/bin/openssl`, macOS's LibreSSL, comes first on `PATH`; it writes the run's EC
  key with explicit curve parameters, which Bun cannot read back (`startNet` in
  `host/web-js/conformance/net.mjs`), so every `conform.mjs` run fails, the async
  lane's `conform` and `conform-browsers` steps included. Fix: put
  Homebrew's OpenSSL 3 first (`PATH=/opt/homebrew/bin:$PATH`). (2026-10-30.)
- **An `EXACT_WEB_DIST` build compiles, then fails renaming its stage.** The
  destination's parent directory does not exist. Create that parent before
  running `host/web/build.mjs --wasm` with an external dist path.
- **`conform.mjs --help` starts conformance.** It has no help flag; an unknown
  flag does not stop the run. Read its usage comment instead. A run against a
  shared wasm root may spawn app builds, which can outlive an interrupted parent.
- **A synthetic conformance fixture crashes with `ENOENT` under the wasm root.**
  Its `// data: <app>` line named an app without a web host (the focus fixture
  first named `hello`), so `--build` made no wasm dist for it. Name an app with
  a web host, and a Linux host when using `--linux` (`caltrain` for the focus
  fixture). (`focus-bubble` conformance, 2026-10-12.)
- **A web size or speed number is inflated.** Cause: a development web build
  carries the agent adapter, install pages and the source map. Fix: measure the
  release: `host/web-js/build.mjs <app> --plan <wasm bake>/app.plan --production`,
  as `scripts/deploy.mjs` builds it.
  The current `metrics.mjs` app.js gate is a different measurement: it calls
  `host/web/build.mjs <app>-web` without `--production`, and prints its three
  app.js lines only with `--long`. Reproduce that invocation when investigating
  a gate violation; a release number cannot be substituted for it.
- **Host code must never set a scroll offset during a pan or fling.** An absolute
  `contentOffset` write while `isTracking`/`isDecelerating` cuts the reader's
  motion: frame rate holds, the motion is wrong ("janky but not dropping frames").
  Defer follows to the end of the drag or deceleration, and apply anchoring and
  estimate corrections as relative adjustments in the same layout pass (Signal
  Clone evening of 2026-10-02; `32805146`, `c03685dc`).
- **A copied Core Animation tree renders blank.** Calling `CALayer(layer:)`
  directly gives an empty layer: a measured copy had zero bounds and no fill
  or sublayers. For a capture, copy values into fresh layers and recursively
  copy children and masks. Keep the live hierarchy intact. (LLP 1083.000, Apple A2.)
- **An sRGB capture test changes the pixel it reads.** AppKit's
  `NSBitmapImageRep.colorAt` returns calibrated RGB even when the bitmap is
  sRGB. Converting that `NSColor` to sRGB again turned measured bytes
  `[128, 0, 127, 255]` into about 58% red and 57% blue. Compare the bitmap's
  components or bytes in its declared color space. (Apple A2 capture test.)
- **A canvas capture still shows the previous order after ranks flush.**
  Cached shadow layers are plain `CALayer`s: changing their `zPosition`
  outside a disabled-actions transaction implicitly animates the depth.
  Flush ranks before capture and disable actions for that flush, including
  mirror writes. A same-batch texture upload then sees the new front sibling.
  (LLP 1083.000, Astra 6 regression.)
- **A view's `accessibilityActionNames()` read in-process is not what
  VoiceOver is offered.** It answered `[]` for a `NodeView` while an
  assistive app read `AXPress`. Cause: that method is the legacy list;
  AppKit's server adds every `accessibilityPerform…` the class overrides and
  then drops each that `isAccessibilitySelectorAllowed(_:)` refuses. Fix: read
  `NSAccessibilityEntryPointActionNames(element)` (exported; AppKit's
  `CopyActionNames` handler calls it), as `ContextMenuMacTests` does, and
  offer an action conditionally through `isAccessibilitySelectorAllowed`. An
  `NSButton` is ignored and its cell is the element, so a native button's
  action goes on its cell (`NativeButtonCellMac`). While the session is
  locked, an `AXUIElement` read from any process stops at the application.
  (X84, 2026-10-12.)
- **An AppKit accessibility action answers the first accessibility error
  recorded while it runs.** AXPress on an inline run, a button, a checkbox or
  a switch landed and answered `kAXErrorAttributeUnsupported` (-25205) to
  another process. Cause: AppKit's request handler ignores the action's
  `Bool` and returns the first error recorded until it returns. The press's update reads values back
  (`accessibilitySubrole()`, `isAccessibilityRequired()`) from a `NodeView`,
  which overrides the legacy `accessibilityAttributeValue`, so AppKit asks
  through the legacy API and records each attribute the view lacks. Fix: an
  `accessibilityPerform…` that runs the app does it after the request returns
  (`DispatchQueue.main.async`), as AppKit's `NSMenuItem` does its AXPress, and
  a test asserts nothing ran inside the call; for AppKit's own control, call
  `super`'s action there. (X78 follow-up, 2026-10-14; buttons, 2026-10-16.)
- **A sub-agent's half-written crate breaks every build in the worktree.**
  Cause: a crate listed in the root `Cargo.toml`'s `members` is resolved by
  every `cargo` command, so one that does not parse or compile yet stops
  builds that never touch it (about ten minutes of the harness's build, LLP
  1101.002 §0 P15). Fix: list it in `exclude` while it is written, which lets
  `cargo build --manifest-path <it>/Cargo.toml` build it alone, and move it
  to `members` once that passes.
- **"I opened it in a terminal" is not "it is running".** `open -na
  Ghostty.app --args -e …` can return success while the window reports "The
  terminal failed to initialize". Before telling a person the app is up,
  confirm the process you launched is alive (the PID recorded at launch:
  launch the binary directly and keep `$!`, then `kill -0 $pid`), and kill
  that recorded PID before retrying — never a PID found by name or pattern
  (`pgrep -f`, `pkill`), which on a shared machine is another lane's
  process as often as yours (LLP 1101.002 §0 P16; `rules/RULES.md`, Fleet).

- **An external native app rebuilds on every unchanged direct Cargo invocation.**
  Cargo treats a missing optional `assets`/`deck` input as perpetually dirty;
  watching its parent recursively would also watch app-local build outputs.
  Use the host builder (`bun exact.mjs windows` for a generated Windows game).
  It recomputes `EXACT_ASSET_ROOTS` before each Cargo invocation; the bake watches
  that inventory for first creation and existing roots for content changes.
  Do not set this variable to a fixed hand-maintained list for direct Cargo.

- **macOS helpers belong in a native resource tree, not `assets/`.** Assets are
  baked update bytes with portable names and capture limits. To ship a helper
  and its package tree, keep them in `server/` beside `app.json` and declare
  `"host": { "macos": { "resources": [{ "from": "server", "to": "Resources/server" }] } }`.
  `bun exact.mjs mac --bundle` copies the tree to `Contents/Resources/server`.
  Executable modes, spaces, `@scope` names and relative links within the tree
  survive; files above 64 MiB are allowed. Source and asset roots cannot be
  used as native resource roots. Links must resolve inside the declared tree.
  The tree is excluded from TypeScript capture and web assets. Its files,
  modes and link targets are binary inputs, so changes require a new binary.
  Snapshot-based delivery captures this tree, including ignored dependencies;
  use `--dirty` when those files differ from the committed source. Mach-O helpers and libraries are signed in
  the bundle, which changes their signature bytes; other files stay identical.
  `exact release` signs these files with the release identity before sealing
  the outer bundle. This field is macOS-only. (Issue #103, 2026-10-07.)

- **A background, border or radius makes a text field your own box.** A text
  field is the platform's own by default. Any such row, including a shorthand,
  a class row or a row on just one conditional arm, makes it bare for its whole
  lifetime. Write `appearance="none"` explicitly when drawing the field yourself.
  With `appearance="auto"`, those rows are refused; remove them to keep the
  platform's background, border and corners. `background-clip` and
  `background-attachment` alone keep the field native. (LLP 1104 r8 D2.)

- **A package's prebuilt library, built by Cargo on a Mac, fails the app's link.** With
  `MACOSX_DEPLOYMENT_TARGET` set, the dylib Xcode 27's `strip` leaves from Cargo's release
  default (strip debug info) is one ld refuses ("mis-aligned LINKEDIT string pool"; the root
  `Cargo.toml` says the same of build scripts). Set `strip = false` in the library's
  `[profile.release]` (`packages/fixtures/vault/library/Cargo.toml`). (LLP 1154, 2026-10-31.)

- **A package's `web.assets` are missing from the web build.** The bake captures a package,
  and its assets with it, only when `app.ts` imports it: import its driver even if the app
  uses nothing from it yet. (LLP 1154, 2026-10-31.)

## Games

- **`exact new --game` refuses `--name` and `--bundle-id`.** Those flags name an app.
  Create the game with `exact new <path> --game`. Its id is `com.exact.<name>` until
  `app.json` says otherwise. Before the first build, set `app.name` and `app.id` in its
  `app.json` (create the file if it is absent). (Camera fixture, 2026-11-12.)

- **Game wrappers under `.shells/` are regenerated.** Edit the root `app.json`,
  `app.contract` and `logic/`, or an authored `render/` crate. Put added logic
  dependencies in `logic/Cargo.toml`, not `.shells/logic/Cargo.toml`.

A game's pitfalls (the world and its saves, game input, its tests, proof and setup)
are in [Pitfalls when writing Exact games](game-pitfalls.md).


## Access hatches

- **Published diagnostics stop gaining keys, or repeated elements overwrite
  one another.** `element.diagnostics` is scoped to the hatch word. The session
  keeps 16 published names, with at most 4,096 bytes per value. Group repeated
  instances under a stable name, for example `publish("gradient", {standard: ..., constrained:
  ..., noLimit: ...})`, and keep each payload within that bound. (UI Gallery's
  27 paint probes, 2026-10-27; `HatchDiagnostics.swift`.)

- **A native view's frame ticket left on costs CPU on a still screen.** A
  live `context.frames` ticket keeps the display link running at the
  display's rate, whether or not the view changes: euxy's step strips, beat
  ticker and chip sweep each took one for life, 0.8% CPU idle on an iPhone 17
  simulator, 0.0% once each stopped its ticket at rest and took a new one
  when its engine started moving (docs/recipes/native-views.md). A view that
  is not shown needs none; a Core Animation animation needs none; chain
  `after(ms)` only while there is work.
- **A layer that draws holds a bitmap of its whole bounds, drawing or not.**
  A `draw(in:)` layer keeps 36 bytes a point² on a 3× iPhone once it has
  displayed, even when it drew nothing. euxy's five step strips each kept a
  full-size playhead layer that is empty while stopped: hidden with its
  `contents` dropped until the playhead shows, 3.2 MB of its 38 MB idle
  footprint went. Give what moves a small layer of its own.

- **A view a hatch adds on macOS hears no click while its window is not key.**
  The click reaches the view by hit test and nothing happens: AppKit spends a
  first click on activating the window unless the view says otherwise, and an
  ancestor's click recognizer holds a plain `mouseDown` back. Give the view
  its own `NSClickGestureRecognizer` (declared with `element.owns(recognizer:)`)
  and override `acceptsFirstMouse(for:)` to return true, as Exact's own
  controls do. Found building the fixture's badge seal (LLP 1075.003.000.001
  §13.10): `tap <node>/<part>` answered `landed: "part"` and the press was
  never counted.
- **An absolutely positioned element a web hatch appends is not where its
  node is.** `position: absolute` resolves against the nearest positioned
  ancestor, which is rarely the hatched node, and a hatch must not restyle the
  node to make it one. Put what you add in the node's own flow (a block with a
  margin). Found the same way: `tree` showed the part's size right and its
  place elsewhere, and the aimed click was refused as outside the node's box.
- **A page module that exports `window` loses the global of that name.**
  `export function window(w)` is the window hatch, and inside that file
  `window.innerWidth` is then the function's property. Reach the global as
  `globalThis` (the hatch's `w.window` is it too).
- **An anchor a web module or a hatch creates itself resolves against `<base>`.**
  Exact sets `<base>` to the app's file root, including the development
  generation when there is one. For a page-relative link in a module, include
  the page's path in `href` and preserve its query for a fragment. A Contract
  link written with just the fragment or query follows the page's address.
  Exact's server supplies the request path and query for prebuilt pages even
  with scripts disabled. On a plain static file host with scripts disabled,
  a prebuilt page's links use the build-time path and query.
- **On Linux, Windows and Android `changed` also means the node's size
  changed.** A hatch that acts whenever `element` is called again (a click, an
  input) loops when its act changes the node's own size, a label's width, say.
  Keep the words the node was last told with and act only when they differ.
  Found building the fixture's Linux hatches (§13.13): the pressing hatch
  pressed itself forever once its label grew a digit.

- **A background, border or radius makes a default button your own box.**
  Rich children and rows the native button refuses do too, including on one
  conditional arm or through a class. `buttonStyle` then refuses with
  `lower-button-style` and says why. Remove the named reason to keep the
  platform's button, or write `appearance="none"` without `buttonStyle` for
  your own box. Explicit `appearance="auto"` admits a radius as a native
  content field but refuses backgrounds, borders and unsupported children.
  (LLP 1104 r10 D1, D2.)

- **A projected segmented control can widen after its tabs become native
  buttons.** The projection supplies the tablist's minimum height and fills
  its content box; the authored children still decide that box's width.
  Native button insets then contribute even though the segmented control
  draws the face. If the row was designed around bare text tabs, write
  `appearance="none"` on those tabs. Native Fixture's header needed this
  after buttons became native by default. (LLP 1059 D2a, LLP 1104 D9.)

- **An AppKit segment's AX child lookup can recurse through its control.**
  Asking the native cell for `AXChildren` while an `NSSegmentedControl`
  overrides its children re-enters the control's override, even when the
  query began at `super.accessibilityChildren()`. Expose the native children
  temporarily during that lookup; test the exposed segment's AX attributes.

- **UIKit menu and alert actions are models, not accessibility elements.**
  Setting or testing `accessibilityTraits` on `UIAction`, `UIMenu` or
  `UIAlertAction` does not change what VoiceOver reads from the presented row
  or button. UIKit's public disabled states also stop selection. Test the
  presented accessibility element when claiming an ARIA projection; leave
  `aria-disabled` actions selectable and declare the UIKit deviation.

- **AppKit's `setAccessibilityEnabled(false)` does not make a control's
  `AXEnabled` false.** Check the exposed control and its cell with
  `accessibilityAttributeValue(.enabled)` or `tree --ax`; checkbox, radio,
  popup, slider and date cells keep reporting enabled until they answer that
  attribute themselves. `NSSwitch` has no cell.

- **Vertical percentage `intersect-margin` follows Chrome's root height.**
  Horizontal percentages use root width. The native sampler matches the
  measured browser behavior, which differs from the W3C draft's all-width
  rule (LLP 1001). Use `px` when the overscan is an absolute distance.

- **Changing accounts can leave a resource's last rows visible after a refused read.**
  Resources keep their previous value on failure. Gate account views while the
  account is pending or failed, and render rows only when their answer's principal
  matches the current principal. Throw `refused(page.denied)` on a query denial.
  An empty successful list would hide an authentication failure. Where a checkout
  has the Snapback client, its accompanying `snapback4/README.md` demonstrates this
  in the complete online password example alongside reload, logout and sign-in
  tests. That guide is not in this repository.


- **A picker path can contain spaces.** Use `pick "attachment" "my photo.png"`
  after the button opens `showPicker("attachment")`. Quote the whole path in
  the interactive command. `type @attachment a.png b.png` deliberately names
  two files; authored-test `pick` and the interactive alias preserve one quoted
  path through both web and native delivery. (EX8, 2026-10-16.)

## `transformDragFor` has one owner at a time

The first valid target keeps ownership until it has no valid binding (LLP 1071).
Several handles may name that target, but another target cannot take over while
it remains valid. In a gallery, mount the handle for the current page; do not
leave a binding on every page or list row. The JS target resolves `transformDragFor`,
`heightDragFor` and `reorderFor` after each commit against current ancestor IDs.
Each binding must name exactly one strict ancestor; self, siblings and duplicate
matching ancestors do not qualify. Changing the binding or ancestor ID cancels a
drag whose target is no longer valid. The compiler's `lower-transform-drag-owners`
warning marks competing binding sites, including targets repeated by a `for`
template. Guards over literal row values or indices that admit at most one
iteration do not count as repetition; an index equality can also select one row
of a dynamic list.
Several handles for one target and mutually exclusive branches do not compete,
including branches inside rows when their condition is shared across rows.
Statically unreachable `if` and `match` arms are excluded, as are targets hidden
by a static class or inline `display="none"`. Inline attributes override the
class. Computed names it cannot resolve stay
unknown. The runtime journal names each passed-over target view and the owner
once, then reports it again only after its valid bindings disappear and return. Read it with
`bun scripts/agent.mjs web logs` (or the native host).

- The root file's first component is the app root. A fixture component placed
  above it changes which component receives routes and may declare resources.
  Keep resources on the root and pass their values to child components.

- **A game proof needs a stable source tree through its last assertion.** Do not
  create scratch directories or run fixture-generating tests alongside it, even
  under an ignored directory: the input reader observes directory metadata.
  Prepare evidence paths first and keep fixture generation separate from proofs.

- **A game agent page freezes its primary GPU module.** A successful dev side-module
  rebuild does not replace that artifact for a new agent drive. Build the primary
  module and restart the dev server before using a drive to verify Rust changes.

- **Read the operation's receipt before assuming its shape.** A targeted `layout`
  returns `node.space.viewport`. A delivered input can return `landError` when
  settling its effects fails; it need not reject the call. Keep that receipt so a
  proof checks the failure without sending the input twice.

- Reloading a wasm-bindgen validator through a new file-URL query can reuse Bun's cached
  JavaScript module. Load a fresh module instance and its matching wasm together; verify a
  declaration added during the dev session without another JSON edit. The table watcher
  uses a unique data URL for each primary build.

- **Declare a system framework used only through an Objective-C category.** An
  import can compile without leaving a symbol reference that links its framework.
  For example, the [limited-library picker](https://developer.apple.com/documentation/photos/phphotolibrary/presentlimitedlibrarypicker%28from%3Acompletionhandler%3A%29) is supplied by PhotosUI;
  without it, Manage crashes with an unrecognized selector. The Apple implementation
  manifest declares `"frameworks": {"PhotosUI": {"ios": "14.0"}}`. Check the built
  module’s load commands and exercise the picker on a device.

- **A selected file does not grant directory enumeration.** On Apple, retain a
  selected file’s parent with `O_SEARCH` for relative lookup. Opening it with
  `O_RDONLY` can fail under the file’s security scope even though the file itself
  is readable. Verify with a file selected from another app’s Documents folder;
  a simulator fixture in the app’s own container does not exercise this boundary.

- **A module name that fails on one target stops that target's boot as a resource.** A
  Contract resource that fails at launch refuses the web app's boot, and
  `attachedPorts`/`attachedDevices` fail `NotSupportedError` on the web by design (LLP
  1133.037 D3). Read such a name from `app.ts`, choosing it or its other target's name by
  the status (`attachedList ? attachedPorts({}) : getPorts({})`), as
  `docs/recipes/usb-hid-serial.md` does.

- **A cached JSON collection can lose another tab’s edits.** `atomicWriteFile`
  protects the replacement, not the read that produced it. Even a fresh read races
  another writer. Use SQLite statements and constraints for shared collections
  (`pattern list-detail`); close each connection in `finally` so other web tabs
  can acquire it.

- **`role="menu"` popovers are positioned at runtime.** On iOS and macOS the platform
  presents `role="menu"` as a native menu (and under the driver as a managed popover),
  so manual `top`/`left` coordinates on the menu box are overridden or drift. Anchor
  the menu via `popovertarget` on its trigger button instead of explicit offsets.

- **A `:hover` look paints over `:checked` while the pointer stays on the control.**
  Because `:hover` composes over the base (which `:checked` folds into) and Contract
  refuses compound or negated state parts such as `:hover:not(:checked)` (LLP 1121 D8),
  express "hover unless selected" by choosing between two elements or a face child with
  `if`/`else` (a conditional `class=` refuses arms whose `:hover` or `:focus-visible`
  looks differ, `lower-state-class`, while working for base, `:checked`, `:disabled`,
  or `:active` rows); omit custom hover paint on platform controls.

- **Same-origin absolute `href` links open outside the router unless `target="_self"` is set.**
  A `link` with an `http(s)://` URL opens externally by default even on the same origin.
  Use a relative path (`path(...)`) for in-app routes, or add `target="_self"` when an
  absolute same-origin URL should navigate in place.

- **Web tests exercising `showNotification` need notifications granted.** Headless Chrome
  denies notification permission by default; add `prefer permission.notifications granted`
  at the top of the `.test.contract` test (or in an interactive `agent web` drive) before
  triggering the notification path.

- **Live clocks cannot feed a `resource` argument directly.** Passing `performanceNow()`
  into a `resource` argument re-requests data every frame (`analyze-resource-clock`), while
  reading `Date.now()` inside `app.ts` does not trigger reactive updates and excludes the
  resource from launch bake and SSR caching. Sample the current timestamp or day key into
  `state` inside an action or timer task (`task` `every(...)`), then pass that state to
  the `resource`.

- **A Markdown editor's `select` reports formatting state, not UTF-16 offsets.** On
  `textarea markup="markdown"`, `select` delivers `MarkdownSelection` (active formats,
  block type, link URL) rather than character indices. Listen to `selectionchange` (whose
  `InputEvent` carries live UTF-16 `selectionStart`/`selectionEnd`, flushed before `press`,
  `key`, and `atompress`) when you need source offsets, or call `format(id, ...)` and
  `setRangeText(id, text)` with omitted offsets to edit the live selection directly.
