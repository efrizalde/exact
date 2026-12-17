# LLP 1105: The status bar's style, declared from state

**Type:** RFC
**Status:** Implemented for linked UIKit apps
**Related:** LLP 1172.023.000, LLP 1242
**Governs:** `apple/system-bars/SystemBars.swift`, `apple/tool/tests/navigation/system_bars.contract`

## 1. Declarations

A page can request light text over a photo and dark text when a compact header
covers the photo. The app knows which header is showing. UIKit owns the bar,
its geometry and the resulting changes to the safe area.

```
column status-bar-style=(compact ? "dark-content" : "light-content") status-bar-animation="fade"
```

`status-bar-style` describes the text. `auto` uses the nearest explicit UIKit
appearance on the view or an ancestor. A dark appearance gives light text and
a light appearance gives dark text. With no override, UIKit supplies the
default. An invalid bound style contributes no preference.

`system-bars-hidden` requests status bar hiding and home indicator auto-hiding.
An explicit false requests visibility. UIKit decides whether to honor a
request. The declaration leaves navigation bars, tab bars and scroll indicator
insets under their existing owners.

## 2. Controller scope

The window and each presented navigation stack hold separate preferences.
UIKit chooses the controller to consult as a sheet changes size or covers
the screen. A page in a pushed stack competes only when it is the top page.
A sheet can request hiding while its presenter keeps light text.

Inspect the retained declarations and their view ancestors at the end of
each scene application. Check again in the navigation controller's
`didShow` callback because UIKit can attach the revealed page after the
revision that popped the detail page. Skip missing placements, hidden branches and branches
with zero opacity. Resolve style and visibility separately. A descendant
wins over its ancestor. Between branches, compare layer depth at the split,
then scene order. Removing the winner reveals the next preference. Without
one, use the controller's normal behavior.

Request a UIKit update only when the resolved value changes. The winning
declaration can request a 0.3 second fade with `status-bar-animation="fade"`.
The default is `none`. Animation alone creates no row. The update schedules
no extra layout pass in the engine.

## 3. Scope and checks

The Apple build selects the controller source for a plan with a style
or visibility declaration and for a reloadable host with native hints.
An animation alone does not select the source.

The linked app uses controller-based status bar appearance. The manifest's
fixed `host.ios.statusBarHidden` option opts out of controller control on
systems that honor it. Other hosts do not consume these UIKit preferences.

Run `cargo test -p exact-apple-tool --lib status_bar_declarations` to check
link selection with and without a declaration. Run
`cargo test -p exact-apple-tool --test navigation_phase system_bars_follow -- --ignored`
to read UIKit preferences in both the plain and colour-scoped builds at
seven checkpoints covering insertion, removal, push, presentation, dismissal
and pop. All seven must match, including the automatic style inside a dark
view and both controller preferences while the sheet is up.

Put the first and last controls against the four local safe edges. Compare
their window coordinates with the top page's UIKit safe area layout guide,
including the presenter's and the sheet's guides separately. Allow less than
half a point per edge. After restoring the bars and again after popping the
detail page, both controls must return to their initial frames.

After each toggle sample the top control and guide in the same page
coordinates after each main run loop commit until the next checkpoint.
UIKit can change its guide later than the visibility preference or leave
it unchanged. The control must follow the sampled guide within half a point
at every observation. The last sample must reach the settled guide. Run
`cargo test -p exact-apple-tool --test navigation_phase status_bar_samples`
to reject a missing sample, a stale endpoint or a control that moves late.
