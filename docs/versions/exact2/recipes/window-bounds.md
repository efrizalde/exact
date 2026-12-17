# Recipe: dock a window and lock its aspect ratio

On macOS, Windows, desktop Linux (X11) and the web, `send bounds = getWindowBounds()`
reads one `WindowBounds` from `@exact/window-management`. Its `screenX` and
`screenY` are the outer frame's top left in the display list's coordinates. Its
`outerWidth` and `outerHeight` include the title bar.

This action docks 12 CSS pixels inside the current display's work area.

```text
action dock
  setBounds(DOMRect(x=details.currentScreen.availLeft + 12, y=details.currentScreen.availTop + 12, width=480, height=302), true)
  setAspectRatio(16 / 9)
```

Placement starts after the action. Omit the boolean for a single
step. Reduce Motion and the frozen test clock also use one step.
`setAspectRatio(0)` unlocks the content's aspect.

## Host behavior

- **macOS:** moves, resizes (with AppKit's resize animation when `animate` is
  `true`), and constrains live resize via `NSWindow.contentAspectRatio`. AppKit
  saves the frame after either the app or the person changes it, so quitting
  while expanded can reopen expanded.
- **Windows:** converts between `getScreenDetails()` CSS pixels and physical
  monitor coordinates across mixed-DPI displays, clamps within the target
  monitor's work area, animates on the frame tick unless Reduce Motion or the
  frozen test clock is active, and enforces content aspect ratio in `WM_SIZING`.
- **Linux (X11 and Wayland):** X11 reads outer bounds, moves and resizes the
  window, and enforces content aspect ratio on resize. Wayland prohibits
  clients from reading or setting global window coordinates, so
  `getWindowBounds()` fails with `NotSupportedError`, while `setBounds` applies
  the requested size and logs the positioning refusal; `setAspectRatio`
  enforces aspect ratio on resize on both backends.
- **Headless / agent drives:** reads and updates the headless viewport
  deterministically (and uses the declared substitute unless the package is
  bound).
- **Web and mobile / terminal:** the web answers `getWindowBounds()` from the
  browser window and refuses `setBounds` and `setAspectRatio`; iOS, Android,
  tvOS and the terminal refuse all three.

See [floating window controls](floating-window.md) for drag regions, level and click-through.
